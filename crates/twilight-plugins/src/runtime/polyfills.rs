//! Confined `rquickjs` sandbox runtime: ESM/CJS module loader, timers, `fetch`, `WebSocket`,
//! `AbortController`/`AbortSignal`, `URL`/`URLSearchParams`, `TextEncoder`/`TextDecoder`,
//! `Intl.DateTimeFormat` (IANA TZ via `chrono-tz`), WebCrypto, `node:crypto`, and `Buffer`.

use crate::error::{PluginError, Result, redact_sensitive_text};
use crate::proxy::{
    ProxyAwareHttpClient, SafeFetchOptions, validate_remote_url,
};
use crate::types::TwilightPluginPermission;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{KeyInit as AesKeyInit, KeyIvInit};
use aes::{Aes128, Aes256};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL};
use chrono::{Datelike, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use futures::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use md5::Md5;
use rand::RngCore;
use reqwest::Method;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::promise::Promised;
use rquickjs::{
    ArrayBuffer, AsyncContext, Ctx, Error as JsError, Function, Module, TypedArray,
    Value as JsValue,
};
use serde_json::{Value as JsonValue, json};
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::{self, Message as WsMessage};
use url::Url;

const MAX_FETCH_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
/// Maximum single plugin log file size before rotating `.log` -> `.log.1` (1 MiB, matching Electron).
pub const PLUGIN_LOG_MAX_BYTES: u64 = 1024 * 1024;
/// Default tail byte budget when reading plugin logs in the UI (20 KiB, matching Electron).
pub const PLUGIN_LOG_DEFAULT_TAIL_BYTES: usize = 20_000;

/// Appends one timestamped, secret-redacted log line to `log_path`, rotating `.log` -> `.log.1` at 1 MiB.
pub fn append_rotating_plugin_log(log_path: &Path, level: &str, msg: &str) -> Result<()> {
    use std::io::Write as _;

    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let redacted = redact_sensitive_text(msg);
    let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let lvl = level.trim().to_ascii_uppercase();
    let entry = format!("[{ts}] [{lvl}] {redacted}\n");
    let entry_bytes = entry.as_bytes();

    if let Ok(meta) = fs::metadata(log_path)
        && meta.len().saturating_add(entry_bytes.len() as u64) > PLUGIN_LOG_MAX_BYTES
    {
        let mut rotated_os = log_path.as_os_str().to_os_string();
        rotated_os.push(".1");
        let rotated_path = PathBuf::from(rotated_os);
        if rotated_path.exists() {
            let _ = fs::remove_file(&rotated_path);
        }
        let _ = fs::rename(log_path, &rotated_path);
    }

    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    file.write_all(entry_bytes)?;
    file.flush()?;
    Ok(())
}

/// Reads the last `max_bytes` of `log_path` as valid UTF-8 (returns empty string if missing).
pub fn read_plugin_log_tail(log_path: &Path, max_bytes: usize) -> Result<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};

    if !log_path.is_file() {
        return Ok(String::new());
    }
    let mut file = fs::File::open(log_path)?;
    let len = file.metadata()?.len();
    let cap = max_bytes.max(1) as u64;
    if len > cap {
        file.seek(SeekFrom::Start(len - cap))?;
    }
    let mut buf = Vec::with_capacity(len.min(cap) as usize);
    file.read_to_end(&mut buf)?;
    let mut start = 0usize;
    while start < buf.len() && (buf[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    Ok(String::from_utf8_lossy(&buf[start..]).into_owned())
}

/// Truncates `log_path` and removes any rotated `.log.1` backup.
pub fn clear_plugin_log(log_path: &Path) -> Result<()> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(log_path, "")?;
    let mut rotated_os = log_path.as_os_str().to_os_string();
    rotated_os.push(".1");
    let rotated_path = PathBuf::from(rotated_os);
    if rotated_path.exists() {
        let _ = fs::remove_file(rotated_path);
    }
    Ok(())
}

const BLOCKED_MODULES: &[&str] = &[
    "fs",
    "node:fs",
    "fs/promises",
    "node:fs/promises",
    "child_process",
    "node:child_process",
    "net",
    "node:net",
    "dgram",
    "node:dgram",
    "tls",
    "node:tls",
    "http",
    "node:http",
    "https",
    "node:https",
    "http2",
    "node:http2",
    "os",
    "node:os",
    "path",
    "node:path",
    "dns",
    "node:dns",
    "cluster",
    "node:cluster",
    "worker_threads",
    "node:worker_threads",
    "vm",
    "node:vm",
    "module",
    "node:module",
    "process",
    "node:process",
    "electron",
    "node:sqlite",
];

/// Shared host state attached per `rquickjs` sandbox instance (timers, sockets, logs, abort handles).
#[derive(Clone)]
pub struct SandboxHostShared {
    pub plugin_id: String,
    pub plugin_root: PathBuf,
    pub log_path: Option<PathBuf>,
    pub log_write_lock: Arc<std::sync::Mutex<()>>,
    pub permissions: Arc<HashSet<TwilightPluginPermission>>,
    pub http: ProxyAwareHttpClient,
    pub allow_loopback_http: bool,
    pub next_id: Arc<AtomicU64>,
    pub timer_tasks: Arc<Mutex<HashMap<u64, JoinHandle<()>>>>,
    pub fetch_bodies: super::fetch_body::BodyPool,
    pub fetch_aborts: Arc<Mutex<HashMap<u64, oneshot::Sender<()>>>>,
    pub ws_senders: Arc<Mutex<HashMap<u64, mpsc::Sender<WsCommand>>>>,
    pub pending_rpcs: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<String>>>>>,
    pub logs: Arc<Mutex<Vec<String>>>,
    pub ctx_holder: Arc<Mutex<Option<AsyncContext>>>,
}

#[derive(Debug)]
pub enum WsCommand {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<u16>, Option<String>),
}

impl SandboxHostShared {
    pub fn has_permission(&self, perm: TwilightPluginPermission) -> bool {
        self.permissions.contains(&perm)
    }

    pub fn require_permission(
        &self,
        perm: TwilightPluginPermission,
    ) -> std::result::Result<(), String> {
        if self.has_permission(perm) {
            Ok(())
        } else {
            Err(format!(
                "plugin `{}` missing required permission `{}`",
                self.plugin_id,
                perm.as_str()
            ))
        }
    }

    pub fn persist_log_line(&self, level: &str, msg: &str) {
        if let Some(path) = &self.log_path {
            let _guard = self.log_write_lock.lock().unwrap_or_else(|e| e.into_inner());
            let _ = append_rotating_plugin_log(path, level, msg);
        }
    }

    pub async fn push_log(&self, level: &str, msg: &str) {
        self.persist_log_line(level, msg);
        let redacted = redact_sensitive_text(msg);
        let line = format!("[{}:{}] {redacted}", self.plugin_id, level);
        let mut logs = self.logs.lock().await;
        if logs.len() >= 500 {
            logs.remove(0);
        }
        logs.push(line);
    }

    /// Cancels all spawned timers, abort handles, and WebSocket tasks on hibernation/teardown.
    pub async fn shutdown_background_tasks(&self) {
        self.fetch_bodies.close();
        {
            let mut timers = self.timer_tasks.lock().await;
            for (_, handle) in timers.drain() {
                handle.abort();
            }
        }
        {
            let mut aborts = self.fetch_aborts.lock().await;
            for (_, tx) in aborts.drain() {
                let _ = tx.send(());
            }
        }
        {
            let mut ws = self.ws_senders.lock().await;
            for (_, tx) in ws.drain() {
                let _ = tx.try_send(WsCommand::Close(Some(1001), Some("plugin shutdown".into())));
            }
        }
        {
            let mut rpcs = self.pending_rpcs.lock().await;
            for (_, tx) in rpcs.drain() {
                let _ = tx.send(Err(PluginError::Aborted("plugin runtime stopped".into())));
            }
        }
    }
}

/// Strictly confined ESM module resolver restricting all file loads to `plugin_root`.
pub struct PluginModuleResolver {
    plugin_root: PathBuf,
}

impl PluginModuleResolver {
    pub fn new(plugin_root: PathBuf) -> Result<Self> {
        let canon = fs::canonicalize(&plugin_root)?;
        Ok(Self { plugin_root: canon })
    }
}

impl Resolver for PluginModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        resolve_specifier(&self.plugin_root, base, name)
            .map_err(|msg| JsError::new_resolving_message(base, name, msg))
    }
}

/// Strictly confined ESM module loader supporting built-in shims, JSON imports, and sandboxed JS files.
pub struct PluginModuleLoader {
    plugin_root: PathBuf,
    pub(super) wallpaper_entry:Option<(PathBuf,String)>,
    pub(super) playlist_bridge_entry:Option<(PathBuf,String)>,
    pub(super) adapted_entry: Option<super::official_bili::Entry>,
}

impl PluginModuleLoader {
    pub fn new(plugin_root: PathBuf) -> Result<Self> {
        let canon = fs::canonicalize(&plugin_root)?;
        Ok(Self { plugin_root: canon, wallpaper_entry:None,playlist_bridge_entry:None,adapted_entry:None })
    }
}

impl Loader for PluginModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        if let Some(src) = builtin_esm_module_source(name) {
            return Module::declare(ctx.clone(), name, src);
        }

        let target = resolve_confined_file(&self.plugin_root, name)
            .map_err(|msg| JsError::new_loading_message(name, msg))?;
        if let Some((_,s))=self.wallpaper_entry.as_ref().filter(|(p,_)|p==&target) {return Module::declare(ctx.clone(),name,s.as_bytes());}
        if let Some((_,s))=self.playlist_bridge_entry.as_ref().filter(|(p,_)|p==&target) {return Module::declare(ctx.clone(),name,s.as_bytes());}
        if let Some(e)=self.adapted_entry.as_ref().filter(|e|e.path==target) {
            return Module::declare(ctx.clone(),name,e.source.as_bytes());
        }
        let raw = fs::read_to_string(&target)
            .map_err(|e| JsError::new_loading_message(name, format!("read failed: {e}")))?;

        let source = if target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            format!("export default {raw};")
        } else {
            raw
        };

        Module::declare(ctx.clone(), name, source)
    }
}

pub fn resolve_specifier(
    canon_root: &Path,
    base: &str,
    name: &str,
) -> std::result::Result<String, String> {
    let clean = name.trim();
    if BLOCKED_MODULES.contains(&clean) {
        return Err(format!(
            "module `{clean}` is blocked by plugin sandbox policy"
        ));
    }
    match clean {
        "@twilight-echo/plugin-api"
        | "crypto"
        | "node:crypto"
        | "buffer"
        | "node:buffer"
        | "url"
        | "node:url" => return Ok(canonical_builtin_name(clean).to_string()),
        _ => {}
    }

    if !clean.starts_with("./") && !clean.starts_with("../") && !clean.starts_with('/') {
        return Err(format!(
            "bare module import `{clean}` is not allowed in plugin sandbox"
        ));
    }
    if clean.starts_with('/') || clean.contains('\0') || clean.contains('\\') {
        return Err(format!("invalid sandbox module path `{clean}`"));
    }

    let base_rel = if base.starts_with("plugin://") {
        base.trim_start_matches("plugin://")
    } else {
        "index.mjs"
    };
    let base_dir = Path::new(base_rel)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let joined = canon_root.join(base_dir).join(clean);
    let found = try_resolve_candidate_file(canon_root, &joined)?;
    let rel = found
        .strip_prefix(canon_root)
        .map_err(|_| "resolved path escaped plugin root".to_string())?;
    let posix = rel.to_string_lossy().replace('\\', "/");
    Ok(format!("plugin://{posix}"))
}

fn canonical_builtin_name(name: &str) -> &str {
    match name {
        "crypto" | "node:crypto" => "builtin:crypto",
        "buffer" | "node:buffer" => "builtin:buffer",
        "url" | "node:url" => "builtin:url",
        "@twilight-echo/plugin-api" => "builtin:plugin-api",
        other => other,
    }
}

fn try_resolve_candidate_file(
    canon_root: &Path,
    candidate: &Path,
) -> std::result::Result<PathBuf, String> {
    let probes = [
        candidate.to_path_buf(),
        candidate.with_extension("mjs"),
        candidate.with_extension("js"),
        candidate.with_extension("cjs"),
        candidate.with_extension("json"),
        candidate.join("index.mjs"),
        candidate.join("index.js"),
        candidate.join("index.cjs"),
    ];
    for p in probes {
        if p.is_file() {
            let canon = fs::canonicalize(&p)
                .map_err(|e| format!("failed canonicalizing `{}`: {e}", p.display()))?;
            if !canon.starts_with(canon_root) {
                return Err(format!(
                    "symlink escape outside plugin root: `{}`",
                    p.display()
                ));
            }
            return Ok(canon);
        }
    }
    Err(format!(
        "module not found inside plugin root: `{}`",
        candidate.display()
    ))
}

fn resolve_confined_file(canon_root: &Path, spec: &str) -> std::result::Result<PathBuf, String> {
    let rel = spec.trim_start_matches("plugin://").trim_start_matches('/');
    if rel.is_empty() || rel.contains("..") {
        return Err(format!("invalid plugin path `{spec}`"));
    }
    let candidate = canon_root.join(rel);
    let canon =
        fs::canonicalize(&candidate).map_err(|e| format!("module not found `{spec}`: {e}"))?;
    if !canon.starts_with(canon_root) {
        return Err(format!("module `{spec}` escaped plugin root"));
    }
    Ok(canon)
}

fn builtin_esm_module_source(name: &str) -> Option<&'static str> {
    match name {
        "builtin:plugin-api" => Some(
            r#"
export const TWILIGHT_PLUGIN_API_VERSION = 4;
export function definePlugin(def) { return def; }
export default { TWILIGHT_PLUGIN_API_VERSION, definePlugin };
"#,
        ),
        "builtin:crypto" => Some(
            r#"
const c = globalThis.__twilight_node_crypto;
export const createHash = c.createHash;
export const createHmac = c.createHmac;
export const randomBytes = c.randomBytes;
export const randomUUID = c.randomUUID;
export const timingSafeEqual = c.timingSafeEqual;
export const createCipheriv = c.createCipheriv;
export const createDecipheriv = c.createDecipheriv;
export const webcrypto = globalThis.crypto;
export default c;
"#,
        ),
        "builtin:buffer" => Some(
            r#"
export const Buffer = globalThis.Buffer;
export default { Buffer: globalThis.Buffer };
"#,
        ),
        "builtin:url" => Some(
            r#"
export const URL = globalThis.URL;
export const URLSearchParams = globalThis.URLSearchParams;
export default { URL: globalThis.URL, URLSearchParams: globalThis.URLSearchParams };
"#,
        ),
        _ => None,
    }
}

/// Installs all Web / Node / Intl / network / CJS sandbox polyfills onto `ctx`.
pub fn install_runtime_polyfills(ctx: &Ctx<'_>, shared: SandboxHostShared) -> Result<()> {
    install_polyfills(ctx,shared,true)
}
/// Immutable built-in programs have Web primitives but no disk module loader.
pub(crate) fn install_builtin_polyfills(ctx:&Ctx<'_>,shared:SandboxHostShared)->Result<()>{
    install_polyfills(ctx,shared,false)
}
fn install_polyfills(ctx:&Ctx<'_>,shared:SandboxHostShared,with_modules:bool)->Result<()>{
    let globals = ctx.globals();

    // 1. JSON-native log sink (synchronously persists rotating disk log + updates in-memory buffer)
    {
        let sh = shared.clone();
        globals
            .set(
                "__twilight_native_log",
                Function::new(ctx.clone(), move |level: String, msg: String| {
                    sh.persist_log_line(&level, &msg);
                    let sh_bg = sh.clone();
                    tokio::spawn(async move {
                        let redacted = redact_sensitive_text(&msg);
                        let line = format!("[{}:{}] {redacted}", sh_bg.plugin_id, level);
                        let mut logs = sh_bg.logs.lock().await;
                        if logs.len() >= 500 {
                            logs.remove(0);
                        }
                        logs.push(line);
                    });
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 2. Async RPC promise completion callbacks
    {
        let sh = shared.clone();
        globals
            .set(
                "__twilight_rpc_resolve",
                Function::new(ctx.clone(), move |rpc_id: u64, payload: String| {
                    let sh = sh.clone();
                    tokio::spawn(async move {
                        if let Some(tx) = sh.pending_rpcs.lock().await.remove(&rpc_id) {
                            let _ = tx.send(Ok(payload));
                        }
                    });
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let sh2 = shared.clone();
        globals
            .set(
                "__twilight_rpc_reject",
                Function::new(ctx.clone(), move |rpc_id: u64, err_msg: String, kind: rquickjs::function::Opt<String>| {
                    let sh = sh2.clone();
                    tokio::spawn(async move {
                        if let Some(tx) = sh.pending_rpcs.lock().await.remove(&rpc_id) {
                            let message = redact_sensitive_text(&err_msg);
                            let error = if kind.0.as_deref() == Some("UserActionRequired") {
                                PluginError::InvalidInput(message)
                            } else {
                                PluginError::Runtime(message)
                            };
                            let _ = tx.send(Err(error));
                        }
                    });
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 3. Timers (`setTimeout` / `clearTimeout` / `setInterval` / `clearInterval`)
    {
        let sh = shared.clone();
        globals
            .set(
                "__twilight_native_schedule_timer",
                Function::new(
                    ctx.clone(),
                    move |timer_id: u64, delay_ms: f64, repeat: bool| {
                        let sh = sh.clone();
                        let sh_map = sh.clone();
                        let clamped_ms = if delay_ms.is_finite() && delay_ms > 0.0 {
                            (delay_ms as u64).min(86_400_000)
                        } else {
                            0
                        };
                        let handle = tokio::spawn(async move {
                            let dur = Duration::from_millis(clamped_ms.max(1));
                            loop {
                                tokio::time::sleep(dur).await;
                                let ctx_opt = sh.ctx_holder.lock().await.clone();
                                let Some(async_ctx) = ctx_opt else {
                                    break;
                                };
                                let keep_going = async_ctx
                                    .with(|ctx| {
                                        let res: rquickjs::Result<bool> = (|| {
                                            let internal: rquickjs::Object =
                                                ctx.globals().get("__twilight_internal")?;
                                            let fire: Function = internal.get("__fireTimer")?;
                                            let out: bool = fire.call((timer_id,))?;
                                            while ctx.execute_pending_job() {}
                                            Ok(out)
                                        })(
                                        );
                                        res.unwrap_or(false)
                                    })
                                    .await;
                                if !repeat || !keep_going {
                                    break;
                                }
                            }
                            sh.timer_tasks.lock().await.remove(&timer_id);
                        });
                        tokio::spawn(async move {
                            sh_map.timer_tasks.lock().await.insert(timer_id, handle);
                        });
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let sh = shared.clone();
        globals
            .set(
                "__twilight_native_cancel_timer",
                Function::new(ctx.clone(), move |timer_id: u64| {
                    let sh = sh.clone();
                    tokio::spawn(async move {
                        if let Some(h) = sh.timer_tasks.lock().await.remove(&timer_id) {
                            h.abort();
                        }
                    });
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 4. UTF-8 helpers + Base64/Hex helpers for TextEncoder/TextDecoder/Buffer
    globals
        .set(
            "__twilight_utf8_encode",
            Function::new(ctx.clone(), js_utf8_encode)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_utf8_decode",
            Function::new(
                ctx.clone(),
                |val: JsValue<'_>| -> rquickjs::Result<String> {
                    let bytes = extract_bytes_from_js(&val)?;
                    Ok(String::from_utf8_lossy(&bytes).into_owned())
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_bytes_encode",
            Function::new(
                ctx.clone(),
                |val: JsValue<'_>, enc: String| -> rquickjs::Result<String> {
                    let bytes = extract_bytes_from_js(&val)?;
                    Ok(encode_bytes_as(&bytes, &enc))
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_bytes_decode",
            Function::new(ctx.clone(), js_bytes_decode)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    // 5. URL parser via `url` crate
    globals
        .set(
            "__twilight_url_parse",
            Function::new(ctx.clone(), |raw: String, base: Option<String>| -> String {
                parse_url_json(&raw, base.as_deref())
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_url_update",
            Function::new(ctx.clone(), update_url_json)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    globals
        .set(
            "__twilight_parse_query",
            Function::new(ctx.clone(), |query: String| {
                serde_json::to_string(
                    &url::form_urlencoded::parse(query.as_bytes()).collect::<Vec<_>>(),
                )
                .unwrap_or_else(|_| "[]".into())
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    // 6. Intl.DateTimeFormat (chrono-tz backed, handles Asia/Shanghai & pre-1970 dates)
    globals
        .set(
            "__twilight_intl_format_dt",
            Function::new(
                ctx.clone(),
                |locale: String, time_zone: String, ms_f64: f64, want_time: bool| -> String {
                    format_intl_datetime(&locale, &time_zone, ms_f64, want_time)
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    // 7. Crypto primitives (WebCrypto + node:crypto)
    globals
        .set(
            "__twilight_random_bytes",
            Function::new(ctx.clone(), js_random_bytes)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_uuid",
            Function::new(ctx.clone(), || uuid::Uuid::new_v4().to_string())
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_digest",
            Function::new(ctx.clone(), js_digest)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_hmac",
            Function::new(ctx.clone(), js_hmac).map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    globals
        .set(
            "__twilight_cipher_op",
            Function::new(ctx.clone(), js_cipher_op)
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    // 8. Networked `fetch` + abort handle
    {
        let sh = shared.clone();
        globals
            .set(
                "__twilight_native_fetch",
                Function::new(
                    ctx.clone(),
                    move |fetch_id: u64,
                          url: String,
                          method: String,
                          headers_json: String,
                          body_val: JsValue<'_>| {
                        let sh = sh.clone();
                        let body_res: std::result::Result<Option<Vec<u8>>, String> =
                            if body_val.is_null() || body_val.is_undefined() {
                                Ok(None)
                            } else {
                                extract_bytes_from_js(&body_val)
                                    .map(Some)
                                    .map_err(|e| e.to_string())
                            };
                        Promised(async move {
                            let body_opt = match body_res {
                                Ok(b) => b,
                                Err(err_msg) => {
                                    return json!({
                                        "__twilightError": true,
                                        "message": redact_sensitive_text(&err_msg),
                                    })
                                    .to_string();
                                }
                            };
                            let res = perform_sandbox_fetch(
                                &sh,
                                fetch_id,
                                &url,
                                &method,
                                &headers_json,
                                body_opt,
                            )
                            .await;
                            match res {
                                Ok(ok_json) => ok_json,
                                Err(err_msg) => json!({
                                    "__twilightError": true,
                                    "message": redact_sensitive_text(&err_msg),
                                })
                                .to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let pool=shared.fetch_bodies.clone();
        globals.set("__twilight_native_fetch_read", Function::new(ctx.clone(), move |id:u64| {let pool=pool.clone();Promised(async move{pool.pull_wire(id).await})})).map_err(|e|PluginError::Runtime(e.to_string()))?;
        let sh_abort = shared.clone();
        globals
            .set(
                "__twilight_native_fetch_abort",
                Function::new(ctx.clone(), move |fetch_id: u64| {
                    let sh = sh_abort.clone();
                    tokio::spawn(async move {
                        if let Some(tx) = sh.fetch_aborts.lock().await.remove(&fetch_id) {
                            let _ = tx.send(());
                        }
                        sh.fetch_bodies.cancel(fetch_id);
                    });
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 9. Networked `WebSocket` bridge via ProxyAwareHttpClient (with HTTP CONNECT proxy support)
    {
        let sh = shared.clone();
        globals
            .set(
                "__twilight_native_ws_connect",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64,
                          ws_url: String,
                          headers_json: String|
                          -> rquickjs::Result<bool> {
                        if sh
                            .require_permission(TwilightPluginPermission::Network)
                            .is_err()
                        {
                            return Ok(false);
                        }
                        let sh = sh.clone();
                        tokio::spawn(async move {
                            run_websocket_session(sh, ws_id, ws_url, headers_json).await;
                        });
                        Ok(true)
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let sh_send = shared.clone();
        globals
            .set(
                "__twilight_native_ws_send",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64,
                          is_binary: bool,
                          val: JsValue<'_>|
                          -> rquickjs::Result<bool> {
                        let cmd = if is_binary {
                            WsCommand::Binary(extract_bytes_from_js(&val)?)
                        } else {
                            let s = val
                                .as_string()
                                .and_then(|st| st.to_string().ok())
                                .unwrap_or_default();
                            WsCommand::Text(s)
                        };
                        let sh = sh_send.clone();
                        tokio::spawn(async move {
                            if let Some(tx) = sh.ws_senders.lock().await.get(&ws_id).cloned() {
                                let _ = tx.send(cmd).await;
                            }
                        });
                        Ok(true)
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let sh_close = shared.clone();
        globals
            .set(
                "__twilight_native_ws_close",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64, code: Option<u16>, reason: Option<String>| {
                        let sh = sh_close.clone();
                        tokio::spawn(async move {
                            if let Some(tx) = sh.ws_senders.lock().await.remove(&ws_id) {
                                let _ = tx.send(WsCommand::Close(code, reason)).await;
                            }
                        });
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 10. Confined CJS `require(spec)` file loader helper
    if with_modules {
        let root = fs::canonicalize(&shared.plugin_root)?;
        globals
            .set(
                "__twilight_native_read_cjs_file",
                Function::new(ctx.clone(), move |base: String, spec: String| -> String {
                    let clean = spec.trim();
                    if BLOCKED_MODULES.contains(&clean) {
                        return json!({ "error": format!("module `{clean}` is blocked by plugin sandbox") }).to_string();
                    }
                    match clean {
                        "@twilight-echo/plugin-api" | "crypto" | "node:crypto" | "buffer"
                        | "node:buffer" | "url" | "node:url" => {
                            return json!({ "builtin": canonical_builtin_name(clean) }).to_string();
                        }
                        _ => {}
                    }
                    match resolve_specifier(&root, &base, clean)
                        .and_then(|resolved| {
                            let target = resolve_confined_file(&root, &resolved)?;
                            let text = fs::read_to_string(&target).map_err(|e| e.to_string())?;
                            let is_json = target
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
                            Ok((resolved, text, is_json))
                        }) {
                        Ok((id, code, is_json)) => json!({ "id": id, "code": code, "isJson": is_json }).to_string(),
                        Err(e) => json!({ "error": e }).to_string(),
                    }
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 11. Install clean JS polyfill harness into globalThis
    ctx.eval::<(), _>(JS_POLYFILL_BOOTSTRAP).map_err(|e| {
        PluginError::Runtime(format!("failed installing JS sandbox polyfills: {e}"))
    })?;

    Ok(())
}

async fn perform_sandbox_fetch(
    shared: &SandboxHostShared,
    fetch_id: u64,
    raw_url: &str,
    method_str: &str,
    headers_json: &str,
    body: Option<Vec<u8>>,
) -> std::result::Result<String, String> {
    shared.require_permission(TwilightPluginPermission::Network)?;

    let parsed =
        validate_remote_url(raw_url, shared.allow_loopback_http).map_err(|e| e.to_string())?;
    let method = Method::from_bytes(method_str.trim().to_ascii_uppercase().as_bytes())
        .map_err(|e| format!("invalid HTTP method `{method_str}`: {e}"))?;

    let mut headers = Vec::new();
    if let Ok(JsonValue::Array(arr)) = serde_json::from_str::<JsonValue>(headers_json) {
        for item in arr {
            if let Some(pair) = item.as_array()
                && pair.len() == 2
                && let (Some(k), Some(v)) = (pair[0].as_str(), pair[1].as_str())
            {
                headers.push((k.to_string(), v.to_string()));
            }
        }
    }

    let (abort_tx, abort_rx) = oneshot::channel::<()>();
    shared.fetch_aborts.lock().await.insert(fetch_id, abort_tx);

    let fut = async {
        let resp = shared
            .http
            .send_with_redirects(
                method,
                parsed.as_str(),
                &headers,
                body,
                SafeFetchOptions {
                    allow_loopback_http: shared.allow_loopback_http,
                    max_bytes: MAX_FETCH_RESPONSE_BYTES,
                    max_redirects: 5,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let status_text = resp.status().canonical_reason().unwrap_or("").to_string();
        let final_url = resp.url().to_string();
        let resp_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|vs| (k.as_str().to_string(), vs.to_string()))
            })
            .collect();
        shared.fetch_bodies.open(fetch_id,resp,MAX_FETCH_RESPONSE_BYTES,shared.http.response_reader_lease().await)?;
        Ok::<_, String>(
            json!({
                "status": status,
                "statusText": status_text,
                "url": final_url,
                "headers": resp_headers,
                "streamed": true,
            })
            .to_string(),
        )
    };

    let result = tokio::select! {
        r = fut => r,
        _ = abort_rx => Err("AbortError: The operation was aborted.".into()),
    };

    shared.fetch_aborts.lock().await.remove(&fetch_id);
    result
}

async fn run_websocket_session(
    shared: SandboxHostShared,
    ws_id: u64,
    ws_url: String,
    headers_json: String,
) {
    let mut headers = Vec::new();
    if let Ok(JsonValue::Array(arr)) = serde_json::from_str::<JsonValue>(&headers_json) {
        for item in arr {
            if let Some(pair) = item.as_array()
                && pair.len() == 2
                && let (Some(k), Some(v)) = (pair[0].as_str(), pair[1].as_str())
            {
                headers.push((k.to_string(), v.to_string()));
            }
        }
    }

    let stream = match shared.http.connect_websocket(&ws_url, &headers).await {
        Ok(s) => s,
        Err(err) => {
            dispatch_ws_js_event(
                &shared,
                ws_id,
                "error",
                json!({ "message": err.to_string() }),
            )
            .await;
            dispatch_ws_js_event(
                &shared,
                ws_id,
                "close",
                json!({ "code": 1006, "reason": err.to_string(), "wasClean": false }),
            )
            .await;
            return;
        }
    };

    let (mut sink, mut source) = stream.split();
    let (tx, mut rx) = mpsc::channel::<WsCommand>(64);
    shared.ws_senders.lock().await.insert(ws_id, tx);

    dispatch_ws_js_event(&shared, ws_id, "open", json!({})).await;

    let write_task = tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            let msg = match cmd {
                WsCommand::Text(s) => WsMessage::Text(s.into()),
                WsCommand::Binary(b) => WsMessage::Binary(b.into()),
                WsCommand::Close(code, reason) => {
                    let frame = code.map(|c| tungstenite::protocol::CloseFrame {
                        code: tungstenite::protocol::frame::coding::CloseCode::from(c),
                        reason: reason.unwrap_or_default().into(),
                    });
                    let _ = sink.send(WsMessage::Close(frame)).await;
                    break;
                }
            };
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg_res) = source.next().await {
        match msg_res {
            Ok(WsMessage::Text(txt)) => {
                dispatch_ws_js_event(
                    &shared,
                    ws_id,
                    "message",
                    json!({ "data": txt.to_string(), "isBinary": false }),
                )
                .await;
            }
            Ok(WsMessage::Binary(bin)) => {
                dispatch_ws_js_event(
                    &shared,
                    ws_id,
                    "message",
                    json!({ "dataB64": B64.encode(&bin), "isBinary": true }),
                )
                .await;
            }
            Ok(WsMessage::Close(frame)) => {
                let (code, reason) = frame
                    .map(|f| (u16::from(f.code), f.reason.to_string()))
                    .unwrap_or((1000, String::new()));
                dispatch_ws_js_event(
                    &shared,
                    ws_id,
                    "close",
                    json!({ "code": code, "reason": reason, "wasClean": true }),
                )
                .await;
                break;
            }
            Ok(WsMessage::Ping(_)) | Ok(WsMessage::Pong(_)) | Ok(WsMessage::Frame(_)) => {}
            Err(err) => {
                dispatch_ws_js_event(
                    &shared,
                    ws_id,
                    "error",
                    json!({ "message": err.to_string() }),
                )
                .await;
                dispatch_ws_js_event(
                    &shared,
                    ws_id,
                    "close",
                    json!({ "code": 1006, "reason": err.to_string(), "wasClean": false }),
                )
                .await;
                break;
            }
        }
    }

    shared.ws_senders.lock().await.remove(&ws_id);
    write_task.abort();
}

async fn dispatch_ws_js_event(
    shared: &SandboxHostShared,
    ws_id: u64,
    kind: &str,
    payload: JsonValue,
) {
    let Some(async_ctx) = shared.ctx_holder.lock().await.clone() else {
        return;
    };
    let kind_s = kind.to_string();
    let payload_s = payload.to_string();
    async_ctx
        .with(|ctx| {
            let _: rquickjs::Result<()> = (|| {
                let internal: rquickjs::Object = ctx.globals().get("__twilight_internal")?;
                let fire: Function = internal.get("__dispatchWs")?;
                fire.call::<_, ()>((ws_id, kind_s, payload_s))?;
                while ctx.execute_pending_job() {}
                Ok(())
            })();
        })
        .await;
}

fn js_utf8_encode<'js>(ctx: Ctx<'js>, text: String) -> rquickjs::Result<TypedArray<'js, u8>> {
    TypedArray::<u8>::new(ctx, text.as_bytes().to_vec())
}

fn js_bytes_decode<'js>(
    ctx: Ctx<'js>,
    text: String,
    enc: String,
) -> rquickjs::Result<TypedArray<'js, u8>> {
    let bytes = decode_str_to_bytes(&text, &enc)
        .map_err(|m| JsError::new_from_js_message("string", "bytes", m))?;
    TypedArray::new(ctx, bytes)
}

fn js_random_bytes<'js>(ctx: Ctx<'js>, len: usize) -> rquickjs::Result<TypedArray<'js, u8>> {
    let capped = len.min(1024 * 1024);
    let mut buf = vec![0u8; capped];
    rand::thread_rng().fill_bytes(&mut buf);
    TypedArray::new(ctx, buf)
}

fn js_digest<'js>(
    ctx: Ctx<'js>,
    alg: String,
    val: JsValue<'js>,
) -> rquickjs::Result<TypedArray<'js, u8>> {
    let bytes = extract_bytes_from_js(&val)?;
    let out = compute_digest(&alg, &bytes)
        .map_err(|m| JsError::new_from_js_message("digest", "Uint8Array", m))?;
    TypedArray::new(ctx, out)
}

fn js_hmac<'js>(
    ctx: Ctx<'js>,
    alg: String,
    key_v: JsValue<'js>,
    data_v: JsValue<'js>,
) -> rquickjs::Result<TypedArray<'js, u8>> {
    let key = extract_bytes_from_js(&key_v)?;
    let data = extract_bytes_from_js(&data_v)?;
    let out = compute_hmac(&alg, &key, &data)
        .map_err(|m| JsError::new_from_js_message("hmac", "Uint8Array", m))?;
    TypedArray::new(ctx, out)
}

fn js_cipher_op<'js>(
    ctx: Ctx<'js>,
    alg: String,
    encrypt: bool,
    auto_pad: bool,
    key_v: JsValue<'js>,
    iv_v: JsValue<'js>,
    data_v: JsValue<'js>,
) -> rquickjs::Result<TypedArray<'js, u8>> {
    let key = extract_bytes_from_js(&key_v)?;
    let iv = extract_bytes_from_js(&iv_v)?;
    let data = extract_bytes_from_js(&data_v)?;
    let out = execute_aes_cipher(&alg, encrypt, auto_pad, &key, &iv, &data)
        .map_err(|m| JsError::new_from_js_message("cipher", "Uint8Array", m))?;
    TypedArray::new(ctx, out)
}

#[allow(unsafe_code)]
fn extract_bytes_from_js(val: &JsValue<'_>) -> rquickjs::Result<Vec<u8>> {
    if let Some(s) = val.as_string() {
        return Ok(s.to_string()?.into_bytes());
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(val.clone())
        && let Some(slice) = unsafe { ta.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(ab) = ArrayBuffer::from_value(val.clone())
        && let Some(slice) = unsafe { ab.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(obj) = val.as_object() {
        if let Ok(ab) = obj.get::<_, ArrayBuffer>("buffer")
            && let Some(slice) = unsafe { ab.as_bytes() }
        {
            let offset: usize = obj.get("byteOffset").unwrap_or(0);
            let len: usize = obj.get("byteLength").unwrap_or(slice.len());
            if offset.saturating_add(len) <= slice.len() {
                return Ok(slice[offset..offset + len].to_vec());
            }
        }
        let len: usize = obj.get("length").unwrap_or(0);
        if len > 0 {
            let mut out = Vec::with_capacity(len.min(32 * 1024 * 1024));
            for i in 0..len {
                let b: u32 = obj.get(i as u32).unwrap_or(0);
                out.push((b & 0xff) as u8);
            }
            return Ok(out);
        }
    }
    Ok(Vec::new())
}

fn encode_bytes_as(bytes: &[u8], enc: &str) -> String {
    match enc.trim().to_ascii_lowercase().as_str() {
        "hex" => {
            let mut out = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(&mut out, "{b:02x}");
            }
            out
        }
        "base64" => B64.encode(bytes),
        "base64url" => B64_URL.encode(bytes),
        "latin1" | "binary" => bytes.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn decode_str_to_bytes(text: &str, enc: &str) -> std::result::Result<Vec<u8>, String> {
    match enc.trim().to_ascii_lowercase().as_str() {
        "hex" => {
            let clean = text.trim();
            if !clean.len().is_multiple_of(2) {
                return Err("odd hex string length".into());
            }
            (0..clean.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).map_err(|e| e.to_string()))
                .collect()
        }
        "base64" => B64.decode(text.trim()).map_err(|e| e.to_string()),
        "base64url" => B64_URL.decode(text.trim()).map_err(|e| e.to_string()),
        "latin1" | "binary" => Ok(text.chars().map(|c| (c as u32 & 0xff) as u8).collect()),
        _ => Ok(text.as_bytes().to_vec()),
    }
}

fn parse_url_json(raw: &str, base: Option<&str>) -> String {
    let parsed = match base {
        Some(b) => Url::parse(b).and_then(|bu| bu.join(raw)),
        None => Url::parse(raw),
    };
    url_info(parsed)
}
fn update_url_json(raw: String, part: String, value: String) -> String {
    use url::quirks as q;
    let result = Url::parse(&raw).and_then(|mut u| {
        match part.as_str() {
            "href" => q::set_href(&mut u, &value)?,
            "protocol" => {
                let _ = q::set_protocol(&mut u, &value);
            }
            "host" => {
                let _ = q::set_host(&mut u, &value);
            }
            "hostname" => {
                let _ = q::set_hostname(&mut u, &value);
            }
            "port" => {
                let _ = q::set_port(&mut u, &value);
            }
            "username" => {
                let _ = q::set_username(&mut u, &value);
            }
            "password" => {
                let _ = q::set_password(&mut u, &value);
            }
            "pathname" => q::set_pathname(&mut u, &value),
            "search" => q::set_search(&mut u, &value),
            "hash" => q::set_hash(&mut u, &value),
            _ => {}
        }
        Ok(u)
    });
    url_info(result)
}
fn url_info(parsed: std::result::Result<Url, url::ParseError>) -> String {
    use url::quirks as q;
    match parsed{Ok(u)=>json!({"ok":true,"href":u.as_str(),"protocol":q::protocol(&u),"origin":q::origin(&u),"username":q::username(&u),"password":q::password(&u),"host":q::host(&u),"hostname":q::hostname(&u),"port":q::port(&u),"pathname":q::pathname(&u),"search":q::search(&u),"hash":q::hash(&u),"params":u.query_pairs().collect::<Vec<_>>()}).to_string(),
    Err(e)=>json!({"ok":false,"error":e.to_string()}).to_string() }
}

fn format_intl_datetime(locale: &str, time_zone: &str, ms_f64: f64, want_time: bool) -> String {
    if !ms_f64.is_finite() {
        return "Invalid Date".into();
    }
    let ms = ms_f64.trunc() as i64;
    let Some(utc_dt) = Utc.timestamp_millis_opt(ms).single() else {
        return "Invalid Date".into();
    };
    let tz_name = if time_zone.trim().is_empty() {
        "UTC"
    } else {
        time_zone.trim()
    };
    let tz: Tz = Tz::from_str(tz_name).unwrap_or(chrono_tz::UTC);
    let local = utc_dt.with_timezone(&tz);

    let y = local.year();
    let m = local.month();
    let d = local.day();
    let h = local.hour();
    let min = local.minute();
    let sec = local.second();

    let is_en_ca = locale.to_ascii_lowercase().starts_with("en-ca") || locale.trim().is_empty();
    let sep = if is_en_ca { '-' } else { '/' };
    if want_time {
        format!("{y:04}{sep}{m:02}{sep}{d:02} {h:02}:{min:02}:{sec:02}")
    } else {
        format!("{y:04}{sep}{m:02}{sep}{d:02}")
    }
}

fn compute_digest(alg: &str, data: &[u8]) -> std::result::Result<Vec<u8>, String> {
    match alg.trim().to_ascii_lowercase().replace('-', "").as_str() {
        "sha256" => Ok(Sha256::digest(data).to_vec()),
        "sha384" => Ok(Sha384::digest(data).to_vec()),
        "sha512" => Ok(Sha512::digest(data).to_vec()),
        "md5" => Ok(Md5::digest(data).to_vec()),
        "sha1" => Ok(sha1_digest(data).to_vec()),
        other => Err(format!("unsupported digest algorithm `{other}`")),
    }
}

fn compute_hmac(alg: &str, key: &[u8], data: &[u8]) -> std::result::Result<Vec<u8>, String> {
    match alg.trim().to_ascii_lowercase().replace('-', "").as_str() {
        "sha256" => {
            let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).map_err(|e| e.to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        "sha512" => {
            let mut m = <Hmac<Sha512> as Mac>::new_from_slice(key).map_err(|e| e.to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        "md5" => {
            let mut m = <Hmac<Md5> as Mac>::new_from_slice(key).map_err(|e| e.to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        other => Err(format!("unsupported HMAC algorithm `{other}`")),
    }
}

fn execute_aes_cipher(
    alg: &str,
    encrypt: bool,
    auto_pad: bool,
    key: &[u8],
    iv: &[u8],
    data: &[u8],
) -> std::result::Result<Vec<u8>, String> {
    match alg.trim().to_ascii_lowercase().as_str() {
        "aes-128-cbc" => {
            use aes::cipher::{BlockDecryptMut, BlockEncryptMut};
            if key.len() != 16 || iv.len() != 16 {
                return Err("aes-128-cbc requires 16-byte key and iv".into());
            }
            if encrypt {
                let enc = cbc::Encryptor::<Aes128>::new_from_slices(key, iv)
                    .map_err(|e| e.to_string())?;
                let mut buf = vec![0u8; data.len() + 16];
                buf[..data.len()].copy_from_slice(data);
                let out = enc
                    .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                    .map_err(|e| format!("encrypt failed: {e}"))?;
                Ok(out.to_vec())
            } else {
                let dec = cbc::Decryptor::<Aes128>::new_from_slices(key, iv)
                    .map_err(|e| e.to_string())?;
                let mut buf = data.to_vec();
                let out = dec
                    .decrypt_padded_mut::<Pkcs7>(&mut buf)
                    .map_err(|e| format!("decrypt failed: {e}"))?;
                Ok(out.to_vec())
            }
        }
        "aes-256-cbc" => {
            use aes::cipher::{BlockDecryptMut, BlockEncryptMut};
            if key.len() != 32 || iv.len() != 16 {
                return Err("aes-256-cbc requires 32-byte key and 16-byte iv".into());
            }
            if encrypt {
                let enc = cbc::Encryptor::<Aes256>::new_from_slices(key, iv)
                    .map_err(|e| e.to_string())?;
                let mut buf = vec![0u8; data.len() + 16];
                buf[..data.len()].copy_from_slice(data);
                let out = enc
                    .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                    .map_err(|e| format!("encrypt failed: {e}"))?;
                Ok(out.to_vec())
            } else {
                let dec = cbc::Decryptor::<Aes256>::new_from_slices(key, iv)
                    .map_err(|e| e.to_string())?;
                let mut buf = data.to_vec();
                let out = dec
                    .decrypt_padded_mut::<Pkcs7>(&mut buf)
                    .map_err(|e| format!("decrypt failed: {e}"))?;
                Ok(out.to_vec())
            }
        }
        "aes-128-ecb" => {
            use aes::cipher::{BlockDecrypt, BlockEncrypt};
            if key.len() != 16 {
                return Err("aes-128-ecb requires 16-byte key".into());
            }
            let cipher = Aes128::new_from_slice(key).map_err(|e| e.to_string())?;
            if encrypt {
                let pad = if auto_pad { 16 - (data.len() % 16) } else { 0 };
                let mut buf = data.to_vec();
                buf.resize(data.len() + pad, pad as u8);
                if !buf.len().is_multiple_of(16) {
                    return Err("unpadded aes-128-ecb plaintext must be 16B aligned".into());
                }
                for chunk in buf.chunks_exact_mut(16) {
                    cipher.encrypt_block(chunk.into());
                }
                Ok(buf)
            } else {
                if data.is_empty() || !data.len().is_multiple_of(16) {
                    return Err("aes-128-ecb ciphertext must be 16B aligned".into());
                }
                let mut buf = data.to_vec();
                for chunk in buf.chunks_exact_mut(16) {
                    cipher.decrypt_block(chunk.into());
                }
                if auto_pad {
                    let pad = *buf.last().unwrap_or(&0) as usize;
                    if pad == 0 || pad > 16 || pad > buf.len() {
                        return Err("invalid PKCS7 padding".into());
                    }
                    buf.truncate(buf.len() - pad);
                }
                Ok(buf)
            }
        }
        other => Err(format!("unsupported cipher `{other}`")),
    }
}

/// FIPS 180-4 SHA-1 implementation for WebCrypto `'SHA-1'` and `node:crypto`.
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

const JS_POLYFILL_BOOTSTRAP: &str = concat!(r#"
(function (global) {
    const internal = global.__twilight_internal || (global.__twilight_internal = {});
    internal.timers = new Map();
    internal.nextTimerId = 1;
    internal.nextFetchId = 1;
    internal.nextWsId = 1;
    internal.sockets = new Map();
    internal.cjsCache = new Map();

    internal.__fireTimer = function (id) {
        const rec = internal.timers.get(id);
        if (!rec) return false;
        if (!rec.repeat) {
            internal.timers.delete(id);
        }
        try {
            rec.fn.apply(global, rec.args);
        } catch (err) {
            global.__twilight_native_log("error", "timer exception: " + (err && err.stack ? err.stack : String(err)));
        }
        return Boolean(rec.repeat && internal.timers.has(id));
    };

    internal.__dispatchWs = function (id, kind, payloadJson) {
        const ws = internal.sockets.get(id);
        if (!ws) return;
        const data = JSON.parse(payloadJson);
        if (kind === "open") {
            ws.readyState = 1;
            ws._emit("open", { type: "open" });
        } else if (kind === "message") {
            let msgData = data.data;
            if (data.isBinary && typeof data.dataB64 === "string") {
                const bytes = global.__twilight_bytes_decode(data.dataB64, "base64");
                msgData = ws.binaryType === "arraybuffer" ? bytes.buffer : bytes;
            }
            ws._emit("message", { type: "message", data: msgData });
        } else if (kind === "error") {
            ws._emit("error", { type: "error", message: data.message || "WebSocket error" });
        } else if (kind === "close") {
            ws.readyState = 3;
            internal.sockets.delete(id);
            ws._emit("close", { type: "close", code: data.code || 1000, reason: data.reason || "", wasClean: Boolean(data.wasClean) });
        }
    };

    global.setTimeout = function (fn, delay = 0, ...args) {
        if (typeof fn !== "function") throw new TypeError("setTimeout callback must be a function");
        const id = internal.nextTimerId++;
        internal.timers.set(id, { fn, args, repeat: false });
        global.__twilight_native_schedule_timer(id, Number(delay) || 0, false);
        return id;
    };
    global.clearTimeout = function (id) {
        internal.timers.delete(id);
        global.__twilight_native_cancel_timer(Number(id) || 0);
    };
    global.setInterval = function (fn, delay = 0, ...args) {
        if (typeof fn !== "function") throw new TypeError("setInterval callback must be a function");
        const id = internal.nextTimerId++;
        internal.timers.set(id, { fn, args, repeat: true });
        global.__twilight_native_schedule_timer(id, Number(delay) || 0, true);
        return id;
    };
    global.clearInterval = global.clearTimeout;
    global.queueMicrotask = function (fn) {
        Promise.resolve().then(fn);
    };

    const formatArgs = (args) => args.map((a) => {
        if (typeof a === "string") return a;
        try { return JSON.stringify(a); } catch (_) { return String(a); }
    }).join(" ");
    global.console = {
        log: (...args) => global.__twilight_native_log("info", formatArgs(args)),
        info: (...args) => global.__twilight_native_log("info", formatArgs(args)),
        warn: (...args) => global.__twilight_native_log("warn", formatArgs(args)),
        error: (...args) => global.__twilight_native_log("error", formatArgs(args)),
        debug: (...args) => global.__twilight_native_log("debug", formatArgs(args)),
    };

    global.TextEncoder = class TextEncoder {
        constructor() { this.encoding = "utf-8"; }
        encode(input = "") { return global.__twilight_utf8_encode(String(input)); }
        encodeInto(source, destination) {
            const bytes = this.encode(source);
            const written = Math.min(bytes.length, destination.length);
            destination.set(bytes.subarray(0, written));
            return { read: source.length, written };
        }
    };
    global.TextDecoder = class TextDecoder {
        constructor(label = "utf-8") { this.encoding = String(label).toLowerCase(); }
        decode(input = new Uint8Array(), options = {}) {
            let bytes = input instanceof Uint8Array ? input : (ArrayBuffer.isView(input) ? new Uint8Array(input.buffer,input.byteOffset,input.byteLength) : new Uint8Array(input));
            if (this._tail?.length) {
                const joined=new Uint8Array(this._tail.length+bytes.length);
                joined.set(this._tail);joined.set(bytes,this._tail.length);bytes=joined;
            }
            this._tail=null;
            if(options.stream && bytes.length){
                let i=bytes.length-1;
                while(i>=0 && bytes.length-i<=3 && (bytes[i]&0xc0)===0x80)--i;
                if(i>=0) {
                    const lead=bytes[i],n=lead>=0xc2 && lead<=0xdf ? 2 : lead>=0xe0 && lead<=0xef ? 3 : lead>=0xf0 && lead<=0xf4 ? 4 : 0;
                    const b=bytes[i+1],valid=b===undefined || !(lead===0xe0 && b<0xa0 || lead===0xed && b>=0xa0 || lead===0xf0 && b<0x90 || lead===0xf4 && b>=0x90);
                    if(n>bytes.length-i && valid){this._tail=bytes.slice(i);bytes=bytes.subarray(0,i);}
                }
            }
            return global.__twilight_utf8_decode(bytes);
        }
    };

    class Buffer extends Uint8Array {
        readUInt16BE(offset = 0) {
            if (!Number.isInteger(offset) || offset < 0 || offset + 2 > this.byteLength)
                throw new RangeError("Buffer readUInt16BE offset is out of range");
            return (this[offset] << 8) | this[offset + 1];
        }
        readUInt32BE(offset = 0) {
            if (!Number.isInteger(offset) || offset < 0 || offset + 4 > this.byteLength)
                throw new RangeError("Buffer readUInt32BE offset is out of range");
            return new DataView(this.buffer, this.byteOffset, this.byteLength).getUint32(offset, false);
        }
        static isBuffer(obj) { return obj instanceof Buffer || (obj instanceof Uint8Array && obj.__isBuffer === true); }
        static byteLength(input, encoding = "utf8") {
            if (typeof input === "string") return Buffer.from(input, encoding).length;
            if (input && typeof input.byteLength === "number") return input.byteLength;
            return 0;
        }
        static from(value, encoding = "utf8") {
            if (typeof value === "string") {
                const raw = global.__twilight_bytes_decode(value, encoding);
                return Buffer._wrap(raw);
            }
            if (value instanceof ArrayBuffer) return Buffer._wrap(new Uint8Array(value));
            if (ArrayBuffer.isView(value)) return Buffer._wrap(new Uint8Array(value.buffer, value.byteOffset, value.byteLength));
            if (Array.isArray(value)) return Buffer._wrap(Uint8Array.from(value));
            throw new TypeError("Unsupported Buffer.from input");
        }
        static alloc(size, fill = 0) {
            const b = new Buffer(Number(size) || 0);
            if (fill !== 0) b.fill(typeof fill === "number" ? fill : 0);
            return b;
        }
        static allocUnsafe(size) { return new Buffer(Number(size) || 0); }
        static concat(list, totalLength) {
            const len = typeof totalLength === "number" ? totalLength : list.reduce((s, x) => s + x.length, 0);
            const out = new Buffer(len);
            let pos = 0;
            for (const item of list) {
                if (pos >= len) break;
                const chunk = item.length > len - pos ? item.subarray(0, len - pos) : item;
                out.set(chunk, pos);
                pos += chunk.length;
            }
            return out;
        }
        static _wrap(u8) {
            const b = new Buffer(u8.length);
            b.set(u8);
            return b;
        }
        get __isBuffer() { return true; }
        toString(encoding = "utf8", start = 0, end = this.length) {
            return global.__twilight_bytes_encode(this.subarray(start, end), encoding);
        }
        equals(other) {
            if (!other || this.length !== other.length) return false;
            for (let i = 0; i < this.length; i++) if (this[i] !== other[i]) return false;
            return true;
        }
    }
    global.Buffer = Buffer;

    // Form encoding differs from encodeURIComponent: spaces are "+" and "~" is escaped.
    function formPart(value) {
        return encodeURIComponent(value).replace(/[!'()~]/g, c => "%" + c.charCodeAt(0).toString(16).toUpperCase()).replace(/%20/g, "+");
    }
    const scalarString = value => {
        const s = String(value);
        return s.toWellFormed ? s.toWellFormed() : s.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]|[\uD800-\uDFFF]/g, part => part.length === 2 ? part : "\uFFFD");
    };
    class URLSearchParams {
        constructor(init = "") {
            this._entries = []; this._change = null;
            if (init != null && typeof init !== "string" && typeof init[Symbol.iterator] === "function") {
                for (const entry of init) { const pair = Array.from(entry); if (pair.length !== 2) throw new TypeError("Expected a name/value pair");
                    this._entries.push(pair.map(scalarString)); }
            } else if (init && typeof init === "object") {
                for (const k of Object.keys(init)) this._entries.push([scalarString(k), scalarString(init[k])]);
            } else if (init != null) this._entries = JSON.parse(global.__twilight_parse_query(scalarString(init).replace(/^\?/, "")));
        }
        _notify() { if (this._change) this._change(this.toString()); }
        get size() {return this._entries.length;}
        append(k,v) { this._entries.push([scalarString(k),scalarString(v)]);this._notify(); }
        set(k,v) { k=scalarString(k);v=scalarString(v);let found=false;
            this._entries=this._entries.filter(pair=>{if(pair[0]!==k)return true;if(found)return false;pair[1]=v;found=true;return true;});
            if(!found)this._entries.push([k,v]);this._notify();
        }
        get(k){k=scalarString(k);const p=this._entries.find(p=>p[0]===k);return p?p[1]:null;}
        getAll(k){k=scalarString(k);return this._entries.filter(p=>p[0]===k).map(p=>p[1]);}
        has(k,v){k=scalarString(k);if(v!==undefined)v=scalarString(v);return this._entries.some(p=>p[0]===k&&(v===undefined||p[1]===v));}
        delete(k,v){k=scalarString(k);if(v!==undefined)v=scalarString(v);this._entries=this._entries.filter(p=>p[0]!==k||(v!==undefined&&p[1]!==v));this._notify();}
        sort(){this._entries.sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0);this._notify();}
        toString(){return this._entries.map(p=>formPart(p[0])+"="+formPart(p[1])).join("&");}
        *entries(){for(let i=0;i<this._entries.length;i++)yield this._entries[i].slice();}
        *keys(){for(const [k] of this)yield k;}
        *values(){for(const [,v] of this)yield v;}
        forEach(fn,that){for(const [k,v] of this)fn.call(that,v,k,this);}
        [Symbol.iterator](){return this.entries();}
    }
    global.URLSearchParams = URLSearchParams;
    global.URL = class URL {
        constructor(input, base = undefined) {
            const info = JSON.parse(global.__twilight_url_parse(scalarString(input), base == null ? null : scalarString(base)));
            if (!info.ok) throw new TypeError("Invalid URL: " + (info.error || input));
            this._info=info;this._params=new URLSearchParams(info.params);
            this._params._change=raw=>this._set("search",raw);
        }
        _set(k,v){const next=JSON.parse(global.__twilight_url_update(this._info.href,k,scalarString(v)));if(!next.ok)throw new TypeError("Invalid URL: "+next.error);
            this._info=next;this._params._entries=next.params;}
        get searchParams(){return this._params;}
        get origin(){return this._info.origin;}
        toString(){return this.href;}
        toJSON(){return this.href;}
    };
    for(const k of ["href","protocol","username","password","host","hostname","port","pathname","search","hash"]){
        Object.defineProperty(global.URL.prototype,k,{enumerable:true,configurable:true,get(){return this._info[k]},set(v){this._set(k,v)}});
    }

    class AbortSignal {
        constructor() {
            this.aborted = false;
            this.reason = undefined;
            this.onabort = null;
            this._listeners = new Set();
        }
        addEventListener(type, fn) {
            if (type === "abort" && typeof fn === "function") {
                if (this.aborted) { try { fn({ type: "abort" }); } catch (_) {} }
                else this._listeners.add(fn);
            }
        }
        removeEventListener(type, fn) {
            if (type === "abort") this._listeners.delete(fn);
        }
        throwIfAborted() {
            if (this.aborted) {
                throw this.reason instanceof Error ? this.reason : new Error(String(this.reason || "AbortError"));
            }
        }
        _trigger(reason) {
            if (this.aborted) return;
            this.aborted = true;
            this.reason = reason === undefined ? new Error("AbortError") : reason;
            const ev = { type: "abort", target: this };
            if (typeof this.onabort === "function") try { this.onabort(ev); } catch (_) {}
            for (const fn of Array.from(this._listeners)) try { fn(ev); } catch (_) {}
            this._listeners.clear();
        }
        static abort(reason) {
            const s = new AbortSignal();
            s._trigger(reason);
            return s;
        }
        static timeout(ms) {
            const s = new AbortSignal();
            global.setTimeout(() => s._trigger(new Error("TimeoutError")), Number(ms) || 0);
            return s;
        }
        static any(signals) {
            const out = new AbortSignal();
            for (const sig of signals || []) {
                if (!sig) continue;
                if (sig.aborted) { out._trigger(sig.reason); return out; }
                sig.addEventListener("abort", () => out._trigger(sig.reason));
            }
            return out;
        }
    }
    global.AbortSignal = AbortSignal;
    global.AbortController = class AbortController {
        constructor() { this.signal = new AbortSignal(); }
        abort(reason) { this.signal._trigger(reason); }
    };

    class Headers {
        constructor(init) {
            this._map = new Map();
            if (init instanceof Headers) {
                for (const [k, v] of init._map.entries()) this._map.set(k, v);
            } else if (Array.isArray(init)) {
                for (const [k, v] of init) this.append(k, v);
            } else if (init && typeof init === "object") {
                for (const k of Object.keys(init)) this.set(k, init[k]);
            }
        }
        append(name, value) {
            const k = String(name).toLowerCase();
            const v = String(value);
            this._map.set(k, this._map.has(k) ? this._map.get(k) + ", " + v : v);
        }
        set(name, value) { this._map.set(String(name).toLowerCase(), String(value)); }
        get(name) { const v = this._map.get(String(name).toLowerCase()); return v === undefined ? null : v; }
        has(name) { return this._map.has(String(name).toLowerCase()); }
        delete(name) { this._map.delete(String(name).toLowerCase()); }
        entries() { return this._map.entries(); }
        forEach(callback, thisArg) {
            if (typeof callback !== "function") throw new TypeError("Headers.forEach requires a callback");
            // Fetch exposes the combined header list in bytewise name order.
            let i = 0;
            while (i < this._map.size) {
                const name = Array.from(this._map.keys()).sort()[i++];
                callback.call(thisArg, this._map.get(name), name, this);
            }
        }
        [Symbol.iterator]() { return this._map.entries(); }
    }
    global.Headers = Headers;

"#, include_str!("fetch_response.js"), r#"

    global.fetch = async function (input, init = {}) {
        const url = typeof input === "string" ? input : (input && input.url ? input.url : String(input));
        const method = String(init.method || (input && input.method) || "GET").toUpperCase();
        const headers = new Headers(init.headers || (input && input.headers) || undefined);
        const signal = init.signal;
        if (signal && signal.aborted) {
            throw signal.reason instanceof Error ? signal.reason : new Error(String(signal.reason || "AbortError"));
        }
        let bodyPayload = null;
        if (init.body !== undefined && init.body !== null) {
            if (typeof init.body === "string") {
                bodyPayload = global.__twilight_utf8_encode(init.body);
            } else if (init.body instanceof URLSearchParams) {
                bodyPayload = global.__twilight_utf8_encode(init.body.toString());
                if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded");
            } else {
                bodyPayload = init.body;
            }
        }
        const fetchId = internal.nextFetchId++;
        let remote;
        const abort=()=>{global.__twilight_native_fetch_abort(fetchId);if(remote)remote.close(signal.reason||new Error("AbortError"));};
        const finish=()=>signal?.removeEventListener("abort",abort);
        signal?.addEventListener("abort",abort);
        const rawJson = await global.__twilight_native_fetch(
            fetchId,
            url,
            method,
            JSON.stringify(Array.from(headers.entries())),
            bodyPayload
        );
        const parsed = JSON.parse(rawJson);
        if (parsed.__twilightError) {
            finish();throw new Error(parsed.message || "fetch failed");
        }
        const bytes = global.__twilight_bytes_decode(parsed.bodyB64 || "", "base64");
        const response=new Response(bytes, {
            status: parsed.status,
            statusText: parsed.statusText,
            url: parsed.url,
            headers: parsed.headers,
        });
        if(parsed.streamed){remote=response._attachRemote(fetchId,finish);if(signal?.aborted){abort();throw signal.reason||new Error("AbortError");}}else finish();
        return response;
    };

    global.WebSocket = class WebSocket {
        constructor(url, protocols = []) {
            this.url = String(url);
            this.readyState = 0;
            this.binaryType = "arraybuffer";
            this.onopen = null;
            this.onmessage = null;
            this.onerror = null;
            this.onclose = null;
            this._listeners = new Map();
            this._id = internal.nextWsId++;
            internal.sockets.set(this._id, this);
            const protos = Array.isArray(protocols) ? protocols : (protocols ? [String(protocols)] : []);
            const headers = protos.length > 0 ? [["Sec-WebSocket-Protocol", protos.join(", ")]] : [];
            const ok = global.__twilight_native_ws_connect(this._id, this.url, JSON.stringify(headers));
            if (!ok) {
                this.readyState = 3;
                internal.sockets.delete(this._id);
                throw new Error("WebSocket blocked by sandbox network permission");
            }
        }
        send(data) {
            if (this.readyState !== 1) throw new Error("WebSocket is not open");
            if (typeof data === "string") {
                global.__twilight_native_ws_send(this._id, false, data);
            } else {
                global.__twilight_native_ws_send(this._id, true, data);
            }
        }
        close(code = 1000, reason = "") {
            if (this.readyState >= 2) return;
            this.readyState = 2;
            global.__twilight_native_ws_close(this._id, Number(code) || 1000, String(reason || ""));
        }
        addEventListener(type, fn) {
            if (typeof fn !== "function") return;
            if (!this._listeners.has(type)) this._listeners.set(type, new Set());
            this._listeners.get(type).add(fn);
        }
        removeEventListener(type, fn) {
            const s = this._listeners.get(type);
            if (s) s.delete(fn);
        }
        _emit(type, ev) {
            const prop = this["on" + type];
            if (typeof prop === "function") try { prop.call(this, ev); } catch (_) {}
            const s = this._listeners.get(type);
            if (s) for (const fn of Array.from(s)) try { fn.call(this, ev); } catch (_) {}
        }
    };
    global.WebSocket.CONNECTING = 0;
    global.WebSocket.OPEN = 1;
    global.WebSocket.CLOSING = 2;
    global.WebSocket.CLOSED = 3;

    const IntlNs = global.Intl || (global.Intl = {});
    IntlNs.DateTimeFormat = class DateTimeFormat {
        constructor(locales = "en-CA", options = {}) {
            this.locale = Array.isArray(locales) ? (locales[0] || "en-CA") : String(locales || "en-CA");
            this.timeZone = String(options.timeZone || "UTC");
            this.wantTime = Boolean(options.hour || options.minute || options.second);
        }
        format(dateInput = Date.now()) {
            const ms = dateInput instanceof Date ? dateInput.getTime() : Number(dateInput);
            return global.__twilight_intl_format_dt(this.locale, this.timeZone, ms, this.wantTime);
        }
        formatToParts(dateInput = Date.now()) {
            const text = this.format(dateInput);
            if (!text || text === "Invalid Date") {
                return [{ type: "literal", value: String(text) }];
            }
            const [datePart, timePart] = text.split(" ");
            const sep = datePart.includes("/") ? "/" : "-";
            const dateSegs = datePart.split(sep);
            if (dateSegs.length !== 3) {
                return [{ type: "literal", value: text }];
            }
            const [yearStr, monthStr, dayStr] = dateSegs;
            const parts = [];
            if (yearStr.startsWith("-")) {
                parts.push({ type: "era", value: "BC" });
                parts.push({ type: "year", value: yearStr.slice(1) });
            } else {
                parts.push({ type: "year", value: yearStr });
            }
            parts.push({ type: "literal", value: sep });
            parts.push({ type: "month", value: monthStr });
            parts.push({ type: "literal", value: sep });
            parts.push({ type: "day", value: dayStr });
            if (timePart) {
                const tSegs = timePart.split(":");
                if (tSegs.length === 3) {
                    parts.push({ type: "literal", value: ", " });
                    parts.push({ type: "hour", value: tSegs[0] });
                    parts.push({ type: "literal", value: ":" });
                    parts.push({ type: "minute", value: tSegs[1] });
                    parts.push({ type: "literal", value: ":" });
                    parts.push({ type: "second", value: tSegs[2] });
                }
            }
            return parts;
        }
    };

    const nodeCrypto = {
        randomBytes(size) { return Buffer._wrap(global.__twilight_random_bytes(Number(size) || 0)); },
        randomUUID() { return global.__twilight_uuid(); },
        timingSafeEqual(a, b) {
            if (!a || !b || a.length !== b.length) return false;
            let diff = 0;
            for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
            return diff === 0;
        },
        createHash(alg) {
            const chunks = [];
            return {
                update(chunk, enc = "utf8") {
                    chunks.push(typeof chunk === "string" ? Buffer.from(chunk, enc) : new Uint8Array(chunk));
                    return this;
                },
                digest(outEnc) {
                    const raw = global.__twilight_digest(String(alg), Buffer.concat(chunks));
                    const buf = Buffer._wrap(raw);
                    return outEnc ? buf.toString(outEnc) : buf;
                },
            };
        },
        createHmac(alg, key) {
            const keyBuf = typeof key === "string" ? Buffer.from(key, "utf8") : new Uint8Array(key);
            const chunks = [];
            return {
                update(chunk, enc = "utf8") {
                    chunks.push(typeof chunk === "string" ? Buffer.from(chunk, enc) : new Uint8Array(chunk));
                    return this;
                },
                digest(outEnc) {
                    const raw = global.__twilight_hmac(String(alg), keyBuf, Buffer.concat(chunks));
                    const buf = Buffer._wrap(raw);
                    return outEnc ? buf.toString(outEnc) : buf;
                },
            };
        },
        createCipheriv(alg, key, iv) {
            let autoPad = true;
            const chunks = [];
            const kBuf = typeof key === "string" ? Buffer.from(key, "utf8") : new Uint8Array(key);
            const ivBuf = iv ? (typeof iv === "string" ? Buffer.from(iv, "utf8") : new Uint8Array(iv)) : new Uint8Array();
            return {
                setAutoPadding(v = true) { autoPad = Boolean(v); return this; },
                update(data, inEnc = "utf8", outEnc) {
                    chunks.push(typeof data === "string" ? Buffer.from(data, inEnc) : new Uint8Array(data));
                    const empty = Buffer.alloc(0);
                    return outEnc ? empty.toString(outEnc) : empty;
                },
                final(outEnc) {
                    const out = Buffer._wrap(global.__twilight_cipher_op(String(alg), true, autoPad, kBuf, ivBuf, Buffer.concat(chunks)));
                    return outEnc ? out.toString(outEnc) : out;
                },
            };
        },
        createDecipheriv(alg, key, iv) {
            let autoPad = true;
            const chunks = [];
            const kBuf = typeof key === "string" ? Buffer.from(key, "utf8") : new Uint8Array(key);
            const ivBuf = iv ? (typeof iv === "string" ? Buffer.from(iv, "utf8") : new Uint8Array(iv)) : new Uint8Array();
            return {
                setAutoPadding(v = true) { autoPad = Boolean(v); return this; },
                update(data, inEnc = "hex", outEnc) {
                    chunks.push(typeof data === "string" ? Buffer.from(data, inEnc) : new Uint8Array(data));
                    const empty = Buffer.alloc(0);
                    return outEnc ? empty.toString(outEnc) : empty;
                },
                final(outEnc) {
                    const out = Buffer._wrap(global.__twilight_cipher_op(String(alg), false, autoPad, kBuf, ivBuf, Buffer.concat(chunks)));
                    return outEnc ? out.toString(outEnc) : out;
                },
            };
        },
    };
    global.__twilight_node_crypto = nodeCrypto;

    global.crypto = {
        getRandomValues(arr) {
            const bytes = global.__twilight_random_bytes(arr.byteLength);
            new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength).set(bytes);
            return arr;
        },
        randomUUID() { return global.__twilight_uuid(); },
        subtle: {
            async digest(algorithm, data) {
                const name = typeof algorithm === "string" ? algorithm : (algorithm && algorithm.name);
                const out = global.__twilight_digest(String(name || ""), data);
                return out.buffer;
            },
        },
    };

    const makeRequire = (currentBase) => function require(spec) {
        const res = JSON.parse(global.__twilight_native_read_cjs_file(currentBase, String(spec)));
        if (res.error) throw new Error(res.error);
        if (res.builtin === "builtin:plugin-api") {
            return { TWILIGHT_PLUGIN_API_VERSION: 4, definePlugin: (d) => d };
        }
        if (res.builtin === "builtin:crypto") return nodeCrypto;
        if (res.builtin === "builtin:buffer") return { Buffer };
        if (res.builtin === "builtin:url") return { URL, URLSearchParams };
        if (internal.cjsCache.has(res.id)) return internal.cjsCache.get(res.id).exports;
        const mod = { exports: {}, id: res.id };
        internal.cjsCache.set(res.id, mod);
        if (res.isJson) {
            mod.exports = JSON.parse(res.code);
            return mod.exports;
        }
        const fn = new Function("exports", "require", "module", "__filename", "__dirname", res.code);
        fn(mod.exports, makeRequire(res.id), mod, res.id, res.id.split("/").slice(0, -1).join("/") || "/");
        return mod.exports;
    };
    if (typeof global.__twilight_native_read_cjs_file === "function") global.require = makeRequire("plugin://index.js");
})(globalThis);
"#);

#[cfg(test)]
mod response_header_callbacks {
    #[test]
    fn fetch_stream_cancelling_one_clone_finishes_pending_read_without_losing_sibling() {
        let runtime = rquickjs::Runtime::new().unwrap();
        let context = rquickjs::Context::full(&runtime).unwrap();
        let result = context.with(|ctx| {
            ctx.eval::<(), _>(super::JS_POLYFILL_BOOTSTRAP).unwrap();
            let test: rquickjs::Promise = ctx.eval(r#"(async()=>{
                let release, opened, aborts=0;
                const demand = new Promise(done=>{opened=done});
                globalThis.__twilight_native_fetch_read = () => new Promise(done=>{release=done;opened()});
                globalThis.__twilight_native_fetch_abort = () => {aborts++};
                globalThis.__twilight_bytes_decode = () => new Uint8Array([65]);
                const r = new Response(); r._attachRemote(9, ()=>{});
                const other = r.clone().body.getReader(), first = r.body.getReader();
                const pending = first.read(); await demand;
                await first.cancel(); const cancelled = await pending;
                if(!cancelled.done || aborts) throw Error("did not detach just the one branch");
                release(JSON.stringify({done:false,data:"QQ=="}));
                const next = await other.read(); await other.cancel();
                return [String(next.value),aborts].join("/");
            })()"#).unwrap();
            test.finish::<String>().unwrap()
        });
        assert_eq!(result, "65/1");
    }

    #[test]
    fn reads_combined_sorted_headers_with_callback_receiver_and_collection() {
        let runtime=rquickjs::Runtime::new().unwrap();
        let context=rquickjs::Context::full(&runtime).unwrap();
        let result=context.with(|ctx|{
            ctx.eval::<(),_>(super::JS_POLYFILL_BOOTSTRAP).unwrap();
            ctx.eval::<String,_>(r#"(()=>{const h=new Response(new Uint8Array(),{headers:[["X-End","a"],["Content-Type","x"],["x-end","b"]]}).headers;
             const rec={rows:[]};h.forEach(function(v,k,owner){if(owner!==h)throw Error("wrong collection");this.rows.push(k+"="+v)},rec);
             let threw=false;try{new Headers().forEach(null)}catch(e){threw=e instanceof TypeError}return rec.rows.join(";")+"/"+threw})()"#).unwrap()
        });
        assert_eq!(result,"content-type=x;x-end=a, b/true");
    }
}
