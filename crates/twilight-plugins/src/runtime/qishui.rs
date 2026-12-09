//! Qishui Music & QQ Music third-party authentication bridge (`qishuiAuthBridge` & `qqmusicAuth`).

use crate::error::{PluginError, Result};
use crate::proxy::{ProxyAwareHttpClient, ProxyConfig};
use crate::runtime::manager::{
    DEFAULT_JS_MEMORY_LIMIT_BYTES, DEFAULT_JS_STACK_SIZE_BYTES, DEFAULT_RPC_TIMEOUT_MS,
    InterruptWatchdog, format_js_error,
};
use crate::runtime::polyfills::{
    PluginModuleLoader, PluginModuleResolver, SandboxHostShared, install_runtime_polyfills,
};
use crate::types::{QISHUI_PLUGIN_ID, QQMUSIC_PLUGIN_ID, TwilightPluginPermission};
use rquickjs::{AsyncContext, AsyncRuntime, Function};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::Duration;
use tokio::sync::{Mutex, RwLock, oneshot};
use tokio::task::JoinHandle;

pub type QqMusicOfficialSignIn = Arc<
    dyn Fn(
            oneshot::Receiver<()>,
        ) -> Pin<Box<dyn Future<Output = std::result::Result<String, String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalProviderAuthSession {
    pub plugin_id: String,
    pub logged_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// QR login payload matching Electron's `QishuiAuthLogin` (`src/core/plugins/qishuiAuthBridge.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QishuiQrLogin {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_data_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_seconds: Option<u64>,
}

/// QR poll result matching Electron's `QishuiAuthCheckResult` (`src/core/plugins/qishuiAuthBridge.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QishuiQrCheckResult {
    pub json: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
}

/// Optional host-supplied backend executing Qishui's QR login handshake.
pub trait QishuiQrBackend: Send + Sync {
    fn get_qr_login(
        &self,
        version_root: PathBuf,
    ) -> Pin<Box<dyn Future<Output = Result<QishuiQrLogin>> + Send + '_>>;

    fn check_qr_login(
        &self,
        version_root: PathBuf,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<QishuiQrCheckResult>> + Send + '_>>;

    fn clear(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>>;
}

const QISHUI_AUTH_ENTRY_FILE: &str = "qishui-auth-v6.cjs";

const QISHUI_AUTH_JS_HARNESS: &str = r#"
(function (global) {
    const mod = global.require("./qishui-auth-v6.cjs");
    if (
        !mod ||
        typeof mod.configure !== "function" ||
        typeof mod.getQrCode !== "function" ||
        typeof mod.checkQrConnect !== "function" ||
        typeof mod.clear !== "function"
    ) {
        throw new Error("汽水音乐安全登录组件接口不完整");
    }
    const config = Object.create(null);
    const updateConfig = (patch) => {
        if (!patch || typeof patch !== "object" || Array.isArray(patch)) return;
        for (const [key, value] of Object.entries(patch)) {
            if (typeof value === "string") {
                config[key] = value;
            }
        }
    };
    mod.configure({
        getConfig: () => ({ ...config }),
        updateConfig,
    });
    const fmtErr = (err) => {
        if (!err || typeof err !== "object") return String(err);
        return err.message ? String(err.message) : String(err);
    };
    global.__twilight_qishui_bridge = {
        async getQrCode(rpcId) {
            try {
                updateConfig({ cookie: "" });
                const envelope = await mod.getQrCode();
                global.__twilight_rpc_resolve(
                    rpcId,
                    JSON.stringify({ envelope: envelope ?? {} })
                );
            } catch (err) {
                global.__twilight_rpc_reject(rpcId, fmtErr(err));
            }
        },
        async checkQrConnect(rpcId, token) {
            try {
                const json = await mod.checkQrConnect(String(token));
                const cookie = typeof config.cookie === "string" ? config.cookie.trim() : "";
                global.__twilight_rpc_resolve(
                    rpcId,
                    JSON.stringify({ json: json ?? {}, cookie })
                );
            } catch (err) {
                global.__twilight_rpc_reject(rpcId, fmtErr(err));
            }
        },
        async clear(rpcId) {
            try {
                for (const key of Object.keys(config)) {
                    delete config[key];
                }
                await mod.clear();
                global.__twilight_rpc_resolve(rpcId, JSON.stringify({ cleared: true }));
            } catch (err) {
                global.__twilight_rpc_reject(rpcId, fmtErr(err));
            }
        },
    };
})(globalThis);
"#;

fn canonicalize_root(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

struct QishuiJsSession {
    version_root: PathBuf,
    shared: SandboxHostShared,
    async_ctx: AsyncContext,
    async_rt: AsyncRuntime,
    drive_task: JoinHandle<()>,
    interrupt_flag: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
}

impl QishuiJsSession {
    async fn start(
        version_root: &Path,
        http: ProxyAwareHttpClient,
        allow_loopback_http: bool,
        timeout: Duration,
    ) -> Result<Self> {
        let entry_path = version_root.join(QISHUI_AUTH_ENTRY_FILE);
        if !entry_path.is_file() {
            return Err(PluginError::NotFound("汽水音乐安全登录组件不存在".into()));
        }
        let canon_root = std::fs::canonicalize(version_root)?;

        let rt = AsyncRuntime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
        rt.set_memory_limit(DEFAULT_JS_MEMORY_LIMIT_BYTES).await;
        rt.set_max_stack_size(DEFAULT_JS_STACK_SIZE_BYTES).await;

        let interrupt_flag = Arc::new(AtomicBool::new(false));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let flag_for_qjs = Arc::clone(&interrupt_flag);
        rt.set_interrupt_handler(Some(Box::new(move || flag_for_qjs.load(Ordering::Relaxed))))
            .await;

        let resolver = PluginModuleResolver::new(canon_root.clone())?;
        let loader = PluginModuleLoader::new(canon_root.clone())?;
        rt.set_loader(resolver, loader).await;

        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let drive_task = tokio::spawn(rt.drive());

        let mut perms = HashSet::new();
        perms.insert(TwilightPluginPermission::Network);
        let shared = SandboxHostShared {
            plugin_id: QISHUI_PLUGIN_ID.to_string(),
            plugin_root: canon_root.clone(),
            log_path: None,
            log_write_lock: Arc::new(std::sync::Mutex::new(())),
            permissions: Arc::new(perms),
            http,
            allow_loopback_http,
            next_id: Arc::new(AtomicU64::new(1)),
            timer_tasks: Arc::new(Mutex::new(Default::default())),
            fetch_bodies: Default::default(),
            fetch_aborts: Arc::new(Mutex::new(Default::default())),
            ws_senders: Arc::new(Mutex::new(Default::default())),
            pending_rpcs: Arc::new(Mutex::new(Default::default())),
            logs: Arc::new(Mutex::new(Vec::new())),
            ctx_holder: Arc::new(Mutex::new(Some(ctx.clone()))),
        };

        let init_res: Result<()> = {
            let _wd = InterruptWatchdog::arm(
                Arc::clone(&interrupt_flag),
                Arc::clone(&shutting_down),
                timeout,
            );
            ctx.with(|c| {
                install_runtime_polyfills(&c, shared.clone())?;
                if let Err(e) = c.eval::<(), _>(QISHUI_AUTH_JS_HARNESS) {
                    return Err(PluginError::Runtime(format_js_error(&c, e)));
                }
                while c.execute_pending_job() {}
                Ok(())
            })
            .await
        };

        if let Err(err) = init_res {
            shutting_down.store(true, Ordering::SeqCst);
            interrupt_flag.store(true, Ordering::SeqCst);
            shared.shutdown_background_tasks().await;
            *shared.ctx_holder.lock().await = None;
            drop(ctx);
            rt.idle().await;
            drop(rt);
            drive_task.abort();
            return Err(err);
        }

        Ok(Self {
            version_root: canon_root,
            shared,
            async_ctx: ctx,
            async_rt: rt,
            drive_task,
            interrupt_flag,
            shutting_down,
        })
    }

    async fn invoke(&self, method: &str, arg: Option<&str>, timeout: Duration) -> Result<String> {
        let rpc_id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);

        let _wd = InterruptWatchdog::arm(
            Arc::clone(&self.interrupt_flag),
            Arc::clone(&self.shutting_down),
            timeout,
        );
        let method_owned = method.to_string();
        let arg_owned = arg.map(ToOwned::to_owned);

        let dispatch_res: Result<()> = self
            .async_ctx
            .with(|c| {
                let bridge: rquickjs::Object = c
                    .globals()
                    .get("__twilight_qishui_bridge")
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                let func: Function = bridge
                    .get(method_owned.as_str())
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                if let Some(token) = arg_owned {
                    func.call::<_, ()>((rpc_id, token))
                        .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                } else {
                    func.call::<_, ()>((rpc_id,))
                        .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                }
                while c.execute_pending_job() {}
                Ok(())
            })
            .await;

        if let Err(err) = dispatch_res {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            if self.interrupt_flag.load(Ordering::SeqCst) {
                return Err(PluginError::Timeout(format!(
                    "qishui auth `{method}` exceeded {}ms timeout",
                    timeout.as_millis()
                )));
            }
            return Err(err);
        }

        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "qishui auth `{method}` timed out after {}ms",
                    timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("qishui auth RPC channel closed".into()))?
    }

    async fn shutdown(self, call_clear: bool) {
        if call_clear {
            let _ = self
                .invoke("clear", None, Duration::from_millis(2_500))
                .await;
        }
        self.shutting_down.store(true, Ordering::SeqCst);
        self.interrupt_flag.store(true, Ordering::SeqCst);
        self.shared.shutdown_background_tasks().await;
        *self.shared.ctx_holder.lock().await = None;
        drop(self.async_ctx);
        self.async_rt.idle().await;
        drop(self.async_rt);
        self.drive_task.abort();
    }
}

/// Production `rquickjs`-backed [`QishuiQrBackend`] executing the plugin's
/// `qishui-auth-v6.cjs` CommonJS module (`configure`, `getQrCode`, `checkQrConnect`, `clear`)
/// inside an isolated sandbox with [`ProxyAwareHttpClient`] and standard runtime polyfills.
pub struct QuickJsQishuiQrBackend {
    http: ProxyAwareHttpClient,
    allow_loopback_http: bool,
    rpc_timeout: Duration,
    session: Mutex<Option<QishuiJsSession>>,
}

impl QuickJsQishuiQrBackend {
    pub fn new(http: ProxyAwareHttpClient, allow_loopback_http: bool) -> Self {
        Self {
            http,
            allow_loopback_http,
            rpc_timeout: Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
            session: Mutex::new(None),
        }
    }

    async fn ensure_session<'a>(
        &self,
        guard: &'a mut Option<QishuiJsSession>,
        version_root: &Path,
    ) -> Result<&'a QishuiJsSession> {
        let entry_path = version_root.join(QISHUI_AUTH_ENTRY_FILE);
        if !entry_path.is_file() {
            return Err(PluginError::NotFound("汽水音乐安全登录组件不存在".into()));
        }
        let canon = canonicalize_root(version_root);
        if guard.as_ref().is_some_and(|s| s.version_root != canon)
            && let Some(old) = guard.take()
        {
            old.shutdown(true).await;
        }
        if guard.is_none() {
            let sess = QishuiJsSession::start(
                version_root,
                self.http.clone(),
                self.allow_loopback_http,
                self.rpc_timeout,
            )
            .await?;
            *guard = Some(sess);
        }
        Ok(guard.as_ref().expect("qishui session initialized"))
    }
}

fn parse_qishui_qr_envelope(raw_json: &str) -> Result<QishuiQrLogin> {
    let parsed: Value = serde_json::from_str(raw_json)?;
    let envelope = parsed.get("envelope").cloned().unwrap_or_else(|| json!({}));
    let data = envelope
        .get("data")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let as_text = |key: &str| -> String {
        data.get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let key = as_text("token");
    let scan_url = as_text("scan_url");
    let qrcode_index_url = as_text("qrcode_index_url");
    let qr_content = if !scan_url.is_empty() {
        Some(scan_url)
    } else if !qrcode_index_url.is_empty() {
        Some(qrcode_index_url)
    } else {
        None
    };
    let raw_image = as_text("qrcode");
    let image_data_url = if raw_image.to_ascii_lowercase().starts_with("data:image/") {
        Some(raw_image)
    } else {
        None
    };
    if key.is_empty() || (qr_content.is_none() && image_data_url.is_none()) {
        return Err(PluginError::Runtime("汽水音乐没有返回有效二维码".into()));
    }
    let expires_in_seconds = data
        .get("expire_time")
        .and_then(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        })
        .filter(|n| n.is_finite() && *n > 0.0)
        .map(|n| (n.floor() as u64).max(1));

    Ok(QishuiQrLogin {
        key,
        qr_content,
        image_data_url,
        expires_in_seconds,
    })
}

impl QishuiQrBackend for QuickJsQishuiQrBackend {
    fn get_qr_login(
        &self,
        version_root: PathBuf,
    ) -> Pin<Box<dyn Future<Output = Result<QishuiQrLogin>> + Send + '_>> {
        Box::pin(async move {
            let mut guard = self.session.lock().await;
            let sess = self.ensure_session(&mut guard, &version_root).await?;
            let raw = sess.invoke("getQrCode", None, self.rpc_timeout).await?;
            parse_qishui_qr_envelope(&raw)
        })
    }

    fn check_qr_login(
        &self,
        version_root: PathBuf,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<QishuiQrCheckResult>> + Send + '_>> {
        Box::pin(async move {
            let mut guard = self.session.lock().await;
            let sess = self.ensure_session(&mut guard, &version_root).await?;
            let raw = sess
                .invoke("checkQrConnect", Some(&key), self.rpc_timeout)
                .await?;
            let parsed: Value = serde_json::from_str(&raw)?;
            let json_val = parsed.get("json").cloned().unwrap_or_else(|| json!({}));
            let cookie = parsed
                .get("cookie")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            Ok(QishuiQrCheckResult {
                json: json_val,
                cookie,
            })
        })
    }

    fn clear(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        Box::pin(async move {
            let existing = self.session.lock().await.take();
            if let Some(sess) = existing {
                let res = sess
                    .invoke("clear", None, Duration::from_millis(5_000))
                    .await;
                sess.shutdown(false).await;
                res?;
            }
            Ok(())
        })
    }
}

/// Manages Qishui Music & QQ Music native authentication window / QR / cookie bridging
/// for marketplace provider plugins inside the Rust host.
#[derive(Clone, Default)]
pub struct QishuiAuthBridge {
    sessions: Arc<RwLock<BTreeMap<String, ExternalProviderAuthSession>>>,
    qr_backend: Arc<RwLock<Option<Arc<dyn QishuiQrBackend>>>>,
    // A host explicitly supplying a compatible backend may run the browser-bound companion.
    external_qr_backend: Arc<AtomicBool>,
    qr_version_root: Arc<RwLock<Option<PathBuf>>>,
    qr_config: Arc<RwLock<BTreeMap<String, String>>>,
    qqmusic_official_sign_in: Arc<StdRwLock<Option<QqMusicOfficialSignIn>>>,
}

impl QishuiAuthBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`QishuiAuthBridge`] pre-wired with the production [`QuickJsQishuiQrBackend`].
    pub fn with_quickjs_backend(http: ProxyAwareHttpClient, allow_loopback_http: bool) -> Self {
        Self {
            qr_backend: Arc::new(RwLock::new(Some(Arc::new(QuickJsQishuiQrBackend::new(
                http,
                allow_loopback_http,
            ))))),
            ..Self::default()
        }
    }

    async fn resolve_qr_backend(&self) -> Result<Arc<dyn QishuiQrBackend>> {
        if let Some(existing) = self.qr_backend.read().await.clone() {
            return Ok(existing);
        }
        let mut guard = self.qr_backend.write().await;
        if let Some(existing) = guard.clone() {
            return Ok(existing);
        }
        let http = ProxyAwareHttpClient::new(ProxyConfig::default())?;
        let backend: Arc<dyn QishuiQrBackend> = Arc::new(QuickJsQishuiQrBackend::new(http, false));
        *guard = Some(Arc::clone(&backend));
        Ok(backend)
    }

    pub fn is_supported_provider(plugin_id: &str) -> bool {
        matches!(plugin_id, QISHUI_PLUGIN_ID | QQMUSIC_PLUGIN_ID)
    }

    pub async fn set_qr_backend(&self, backend: Option<Arc<dyn QishuiQrBackend>>) {
        let external = backend.is_some();
        *self.qr_backend.write().await = backend;
        self.external_qr_backend.store(external, Ordering::Release);
    }

    pub fn has_external_qr_backend(&self) -> bool {
        self.external_qr_backend.load(Ordering::Acquire)
    }

    /// The worker forwards QR calls to the parent over IPC, so negotiate its backend at startup.
    pub fn for_worker(external_qr_backend: bool) -> Self {
        let bridge = Self::new();
        bridge.external_qr_backend.store(external_qr_backend, Ordering::Release);
        bridge
    }

    pub fn set_qqmusic_official_sign_in(&self, handler: Option<QqMusicOfficialSignIn>) {
        if let Ok(mut guard) = self.qqmusic_official_sign_in.write() {
            *guard = handler;
        }
    }

    pub fn has_qqmusic_official_sign_in(&self) -> bool {
        self.qqmusic_official_sign_in
            .read()
            .ok()
            .is_some_and(|g| g.is_some())
    }

    pub async fn invoke_qqmusic_official_login(
        &self,
        cancel: oneshot::Receiver<()>,
    ) -> Result<Value> {
        let handler = self
            .qqmusic_official_sign_in
            .read()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| PluginError::Runtime("此宿主不支持 QQ 音乐官方网页登录".into()))?;
        let raw = handler(cancel).await.map_err(PluginError::Runtime)?;
        if let Ok(parsed) = serde_json::from_str::<Value>(&raw)
            && parsed.is_object()
        {
            return Ok(parsed);
        }
        Ok(Value::String(raw))
    }

    /// Initiates a Qishui QR login challenge matching `QishuiAuthBridge.getQrLogin`.
    pub async fn get_qr_login(&self, version_root: &Path) -> Result<QishuiQrLogin> {
        let backend = self.resolve_qr_backend().await?;
        self.qr_config
            .write()
            .await
            .insert("cookie".into(), String::new());
        let mut login = backend.get_qr_login(version_root.to_path_buf()).await?;
        login.key = login.key.trim().to_string();
        login.qr_content = login
            .qr_content
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        login.image_data_url = login
            .image_data_url
            .map(|s| s.trim().to_string())
            .filter(|s| s.to_ascii_lowercase().starts_with("data:image/"));
        if login.key.is_empty()
            || (login.qr_content.is_none() && login.image_data_url.is_none())
        {
            return Err(PluginError::Runtime("汽水音乐没有返回有效二维码".into()));
        }
        if let Some(exp) = login.expires_in_seconds {
            login.expires_in_seconds = Some(exp.max(1));
        }
        *self.qr_version_root.write().await = Some(canonicalize_root(version_root));
        Ok(login)
    }

    /// Polls a Qishui QR login token matching `QishuiAuthBridge.checkQrLogin`.
    pub async fn check_qr_login(
        &self,
        version_root: &Path,
        key: &str,
    ) -> Result<QishuiQrCheckResult> {
        let token = key.trim();
        if token.is_empty() || token.len() > 1024 {
            return Err(PluginError::InvalidInput("汽水二维码密钥无效".into()));
        }
        let backend = self.resolve_qr_backend().await?;
        let mut res = backend
            .check_qr_login(version_root.to_path_buf(), token.to_string())
            .await?;
        *self.qr_version_root.write().await = Some(canonicalize_root(version_root));
        let cookie = res
            .cookie
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let final_cookie = match cookie {
            Some(c) => {
                self.qr_config
                    .write()
                    .await
                    .insert("cookie".into(), c.clone());
                let _ = self.complete_cookie_login(QISHUI_PLUGIN_ID, &c, None).await;
                Some(c)
            }
            None => self
                .qr_config
                .read()
                .await
                .get("cookie")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        };
        res.cookie = final_cookie;
        Ok(res)
    }

    /// Clears Qishui QR auth state matching `QishuiAuthBridge.clear`.
    pub async fn clear(&self, version_root: Option<&Path>) -> Result<()> {
        if let Some(req_root) = version_root {
            let req_canon = canonicalize_root(req_root);
            let current = self.qr_version_root.read().await.clone();
            if let Some(cur) = current
                && cur != req_canon
            {
                return Ok(());
            }
        }
        *self.qr_version_root.write().await = None;
        self.qr_config.write().await.clear();
        let backend = self.qr_backend.read().await.clone();
        if let Some(backend) = backend {
            backend.clear().await?;
        }
        Ok(())
    }

    /// Validates whether a captured cookie string carries valid session credentials.
    pub fn validate_cookie(plugin_id: &str, cookie: &str) -> Result<()> {
        let trimmed = cookie.trim();
        if trimmed.is_empty() {
            return Err(PluginError::InvalidInput(
                "cookie string must not be empty".into(),
            ));
        }
        match plugin_id {
            QISHUI_PLUGIN_ID => {
                let has_token = trimmed.contains("sessionid")
                    || trimmed.contains("sid_tt")
                    || trimmed.contains("passport_csrf_token");
                if !has_token {
                    return Err(PluginError::InvalidInput(
                        "Qishui cookie missing sessionid/sid_tt/passport_csrf_token".into(),
                    ));
                }
            }
            QQMUSIC_PLUGIN_ID => {
                let has_token = trimmed.contains("qqmusic_key")
                    || trimmed.contains("qm_keyst")
                    || trimmed.contains("uin=");
                if !has_token {
                    return Err(PluginError::InvalidInput(
                        "QQMusic cookie missing qqmusic_key/qm_keyst/uin".into(),
                    ));
                }
            }
            other => {
                return Err(PluginError::InvalidInput(format!(
                    "unsupported external auth bridge plugin `{other}`"
                )));
            }
        }
        Ok(())
    }

    pub async fn complete_cookie_login(
        &self,
        plugin_id: &str,
        cookie: &str,
        account_name: Option<String>,
    ) -> Result<ExternalProviderAuthSession> {
        Self::validate_cookie(plugin_id, cookie)?;
        let session = ExternalProviderAuthSession {
            plugin_id: plugin_id.to_string(),
            logged_in: true,
            account_name,
            cookie: Some(cookie.trim().to_string()),
            extra: BTreeMap::new(),
        };
        self.sessions
            .write()
            .await
            .insert(plugin_id.to_string(), session.clone());
        Ok(session)
    }

    pub async fn get_status(&self, plugin_id: &str) -> Value {
        let map = self.sessions.read().await;
        if let Some(s) = map.get(plugin_id) {
            json!({
                "loggedIn": s.logged_in,
                "accountName": s.account_name,
                "cookie": s.cookie,
            })
        } else {
            json!({
                "loggedIn": false,
            })
        }
    }

    pub async fn logout(&self, plugin_id: &str) {
        self.sessions.write().await.remove(plugin_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockQishuiQr {
        cleared: Arc<AtomicUsize>,
    }

    impl QishuiQrBackend for MockQishuiQr {
        fn get_qr_login(
            &self,
            _version_root: PathBuf,
        ) -> Pin<Box<dyn Future<Output = Result<QishuiQrLogin>> + Send + '_>> {
            Box::pin(async {
                Ok(QishuiQrLogin {
                    key: "qr-token-123".into(),
                    qr_content: Some("https://qishui.example/scan?token=qr-token-123".into()),
                    image_data_url: Some("data:image/png;base64,AAAA".into()),
                    expires_in_seconds: Some(120),
                })
            })
        }

        fn check_qr_login(
            &self,
            _version_root: PathBuf,
            key: String,
        ) -> Pin<Box<dyn Future<Output = Result<QishuiQrCheckResult>> + Send + '_>> {
            Box::pin(async move {
                Ok(QishuiQrCheckResult {
                    json: json!({ "status": "confirmed", "token": key }),
                    cookie: Some("sessionid=qs_confirmed_777".into()),
                })
            })
        }

        fn clear(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
            let c = Arc::clone(&self.cleared);
            Box::pin(async move {
                c.fetch_add(1, Ordering::AcqRel);
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn qishui_qr_lifecycle_and_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let bridge = QishuiAuthBridge::new();

        // Missing qishui-auth-v6.cjs without backend yields Electron-compatible error
        let err = bridge.get_qr_login(tmp.path()).await.unwrap_err();
        assert!(err.to_string().contains("汽水音乐安全登录组件不存在"));

        let cleared = Arc::new(AtomicUsize::new(0));
        bridge
            .set_qr_backend(Some(Arc::new(MockQishuiQr {
                cleared: Arc::clone(&cleared),
            })))
            .await;

        let qr = bridge.get_qr_login(tmp.path()).await.unwrap();
        assert_eq!(qr.key, "qr-token-123");
        assert_eq!(
            qr.qr_content.as_deref(),
            Some("https://qishui.example/scan?token=qr-token-123")
        );
        assert_eq!(qr.expires_in_seconds, Some(120));

        // Invalid token rejected
        assert!(bridge.check_qr_login(tmp.path(), "   ").await.is_err());

        let checked = bridge.check_qr_login(tmp.path(), "qr-token-123").await.unwrap();
        assert_eq!(checked.json["status"], "confirmed");
        assert_eq!(checked.cookie.as_deref(), Some("sessionid=qs_confirmed_777"));
        assert_eq!(bridge.get_status(QISHUI_PLUGIN_ID).await["loggedIn"], true);

        // Clearing with different root does not clear active root
        let other = tmp.path().join("other");
        bridge.clear(Some(&other)).await.unwrap();
        assert_eq!(cleared.load(Ordering::Acquire), 0);

        // Clearing with active root invokes backend clear
        bridge.clear(Some(tmp.path())).await.unwrap();
        assert_eq!(cleared.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn qqmusic_official_login_parses_credential_json() {
        let bridge = QishuiAuthBridge::new();
        assert!(!bridge.has_qqmusic_official_sign_in());
        let (_tx, rx) = oneshot::channel();
        assert!(bridge.invoke_qqmusic_official_login(rx).await.is_err());

        bridge.set_qqmusic_official_sign_in(Some(Arc::new(|_cancel| {
            Box::pin(async {
                Ok(json!({
                    "musicid": "987654",
                    "str_musicid": "987654",
                    "musickey": "qm_key_secret",
                    "loginType": 2
                })
                .to_string())
            })
        })));
        assert!(bridge.has_qqmusic_official_sign_in());

        let (_tx, rx) = oneshot::channel();
        let cred = bridge.invoke_qqmusic_official_login(rx).await.unwrap();
        assert_eq!(cred["musicid"], "987654");
        assert_eq!(cred["musickey"], "qm_key_secret");
        assert_eq!(cred["loginType"], 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn default_plugin_manager_executes_real_quickjs_qishui_auth_v6_cjs_end_to_end() {
        use crate::ncm::gateway::PureRustNcmGateway;
        use crate::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
        use crate::runtime::manager::{PluginManager, PluginManagerConfig};
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let clear_hits = Arc::new(AtomicUsize::new(0));
        let qr_hits = Arc::new(AtomicUsize::new(0));
        let clear_hits_srv = Arc::clone(&clear_hits);
        let qr_hits_srv = Arc::clone(&qr_hits);
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let clear_hits = Arc::clone(&clear_hits_srv);
                let qr_hits = Arc::clone(&qr_hits_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let body = if path == "/qr" {
                        qr_hits.fetch_add(1, Ordering::AcqRel);
                        json!({
                            "token": "qs-real-token-42",
                            "scan_url": "https://bff-pc.qishui.com/light/invoke/scan_login?token=qs-real-token-42",
                            "qrcode": "data:image/png;base64,REALQRCODE",
                            "expire_time": 120
                        })
                        .to_string()
                    } else if path == "/clear" {
                        clear_hits.fetch_add(1, Ordering::AcqRel);
                        json!({ "ok": true }).to_string()
                    } else {
                        json!({ "ok": false }).to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let plugins_dir = tmp.path().join("plugins");
        let plugin_dir = plugins_dir.join("qishui");
        std::fs::create_dir_all(&plugin_dir).unwrap();

        std::fs::write(
            plugin_dir.join("plugin.json"),
            json!({
                "id": QISHUI_PLUGIN_ID,
                "name": "Qishui Provider",
                "version": "1.0.0",
                "description": "Integration test provider for QuickJsQishuiQrBackend",
                "author": "Test",
                "license": "MIT",
                "type": ["provider"],
                "main": "index.mjs",
                "engines": { "twilightEcho": ">=0.20.0" },
                "apiVersion": 4,
                "permissions": ["network"]
            })
            .to_string(),
        )
        .unwrap();

        // Fixture qishui-auth-v6.cjs matching Electron's exact QishuiAuthModule contract
        let cjs_src = format!(
            r#"
let hooks = null;
let configureCount = 0;

module.exports = {{
  configure(nextHooks) {{
    hooks = nextHooks;
    configureCount += 1;
  }},
  async getQrCode() {{
    hooks.updateConfig({{ msToken: "secret-ms-token-not-leaked" }});
    const resp = await fetch("http://{addr}/qr");
    const data = await resp.json();
    return {{ message: "success", data }};
  }},
  async checkQrConnect(token) {{
    const current = hooks.getConfig();
    if (token !== "qs-real-token-42") {{
      throw new Error("unexpected token: " + token);
    }}
    hooks.updateConfig({{ cookie: "sessionid=qs_real_quickjs_session; sid_tt=abc" }});
    return {{
      message: "success",
      data: {{
        error_code: 0,
        status: "3",
        configureCount,
        sawMsToken: current.msToken === "secret-ms-token-not-leaked",
        cookieClearedBeforeQr: current.cookie === ""
      }}
    }};
  }},
  async clear() {{
    await fetch("http://{addr}/clear");
  }}
}};
"#
        );
        std::fs::write(plugin_dir.join("qishui-auth-v6.cjs"), cjs_src).unwrap();

        std::fs::write(
            plugin_dir.join("index.mjs"),
            r#"
export default {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: "qishui",
      name: "汽水音乐",
      capabilities: ["login"],
      async checkLogin() {
        const qr = await ctx.twilight.qishuiAuth.getQrLogin();
        const checked = await ctx.twilight.qishuiAuth.checkQrLogin(qr.key);
        const status = await ctx.twilight.qishuiAuth.getStatus();
        await ctx.twilight.qishuiAuth.clear();
        return { qr, checked, status };
      }
    });
  }
};
"#,
        )
        .unwrap();

        let state_file = tmp.path().join("plugin-states.json");
        std::fs::write(
            &state_file,
            json!({
                QISHUI_PLUGIN_ID: {
                    "enabled": true,
                    "installedAt": "2026-11-22T00:00:00Z",
                    "updatedAt": "2026-11-22T00:00:00Z",
                    "source": "directory"
                }
            })
            .to_string(),
        )
        .unwrap();

        let http = ProxyAwareHttpClient::new(ProxyConfig {
            mode: ProxyMode::Off,
            ..Default::default()
        })
        .unwrap();
        let pm = PluginManager::new(
            PluginManagerConfig {
                plugins_dir,
                bundled_plugins_dir: None,
                data_root: tmp.path().join("data"),
                state_file,
                host_version: "0.20.0".into(),
                allow_loopback_http: true,
                idle_hibernate_ms: 0,
                official_ncm_login_available: false,
            },
            http.clone(),
            PureRustNcmGateway::new(http, Default::default()),
            None,
        );

        // Intentionally DO NOT call pm.qishui_auth().set_qr_backend(...) — default QuickJsQishuiQrBackend must work out-of-the-box!
        pm.discover_plugins().await.unwrap();
        let out = pm
            .invoke_provider(QISHUI_PLUGIN_ID, "qishui", "checkLogin", &[], None)
            .await
            .unwrap();

        assert_eq!(out["qr"]["key"], "qs-real-token-42");
        assert_eq!(
            out["qr"]["qrContent"],
            "https://bff-pc.qishui.com/light/invoke/scan_login?token=qs-real-token-42"
        );
        assert_eq!(out["qr"]["imageDataUrl"], "data:image/png;base64,REALQRCODE");
        assert_eq!(out["qr"]["expiresInSeconds"], 120);
        assert!(out["qr"].get("msToken").is_none());

        assert_eq!(out["checked"]["json"]["data"]["status"], "3");
        assert_eq!(out["checked"]["json"]["data"]["configureCount"], 1);
        assert_eq!(out["checked"]["json"]["data"]["sawMsToken"], true);
        assert_eq!(out["checked"]["json"]["data"]["cookieClearedBeforeQr"], true);
        assert_eq!(
            out["checked"]["cookie"],
            "sessionid=qs_real_quickjs_session; sid_tt=abc"
        );
        assert_eq!(out["status"]["loggedIn"], true);

        assert_eq!(qr_hits.load(Ordering::Acquire), 1);
        assert_eq!(clear_hits.load(Ordering::Acquire), 1);

        // Incomplete module exports fail cleanly with Electron-compatible error message
        let bad_dir = tmp.path().join("bad-qishui");
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::write(
            bad_dir.join("qishui-auth-v6.cjs"),
            "module.exports = { configure() {} };",
        )
        .unwrap();
        let err = pm.qishui_auth().get_qr_login(&bad_dir).await.unwrap_err();
        assert!(
            err.to_string().contains("汽水音乐安全登录组件接口不完整"),
            "unexpected error: {err}"
        );

        pm.shutdown_all().await;
        srv.abort();
    }
}
