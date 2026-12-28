//! Proxy auto-probing (`127.0.0.1:<port>` + env + `NO_PROXY`), redirect-safe bounded HTTP(S)
//! downloads, and proxy-tunnelled WebSocket connections for plugins and NCM gateway.

use crate::error::{PluginError, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use futures::StreamExt;
use http::header::{HeaderName, HeaderValue};
use reqwest::{Method, Proxy, Response, redirect::Policy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, client_async_tls, connect_async};
use url::Url;

/// Common local proxy ports probed in parallel in `ProxyMode::Auto` (Clash/Mihomo/v2rayN/etc.).
pub const COMMON_PROXY_PORTS: &[u16] =
    &[7890, 7897, 10809, 10808, 1080, 1081, 8080, 8888, 2080, 9910];

/// How long an empty local probe is trusted. Windows takes about two seconds to refuse a closed
/// loopback port, so every scan costs its full timeout; repeating it per media range starves playback.
const EMPTY_PROBE_TTL: Duration = Duration::from_secs(30);

static INIT_RUSTLS_PROVIDER: Once = Once::new();

pub fn ensure_rustls_crypto_provider() {
    INIT_RUSTLS_PROVIDER.call_once(|| {
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    Auto,
    Custom,
    Off,
}

/// Where the active proxy came from. A user-configured or environment proxy is a policy the media
/// path must honour; a local port that merely accepted a TCP probe is only a guess and may be any
/// local service, so media requests may bypass it when it fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxySource {
    Configured,
    LocalProbe,
}

/// Whether a media request answered through `source` should be retried on the public direct
/// route. `status` is `None` when the proxied request failed before any response arrived.
fn media_retry_direct(source: ProxySource, status: Option<reqwest::StatusCode>) -> bool {
    source == ProxySource::LocalProbe
        && status.is_none_or(|s| s.is_client_error() || s.is_server_error())
}

/// Only the grant owner knows whether a redirect or a successful response is usable.
/// On failure, replay the original request once, not a URL supplied by a local web server.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaRoute {
    Auto,
    UsedProbe,
    SkipProbe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_proxy: Option<String>,
    #[serde(default = "default_probe_ports")]
    pub probe_ports: Vec<u16>,
    #[serde(default = "default_request_timeout_ms")]
    pub request_timeout_ms: u64,
    #[serde(default)]
    pub auto_probe_local_ports: bool,
}

fn default_probe_ports() -> Vec<u16> {
    COMMON_PROXY_PORTS.to_vec()
}

fn default_request_timeout_ms() -> u64 {
    25_000
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Auto,
            custom_url: None,
            no_proxy: None,
            probe_ports: default_probe_ports(),
            request_timeout_ms: default_request_timeout_ms(),
            auto_probe_local_ports: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SafeFetchOptions {
    pub allow_loopback_http: bool,
    pub max_bytes: usize,
    pub max_redirects: usize,
}

impl Default for SafeFetchOptions {
    fn default() -> Self {
        Self {
            allow_loopback_http: false,
            max_bytes: 16 * 1024 * 1024,
            max_redirects: 5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SafeHttpResponse {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

/// Checks whether a parsed host string represents loopback (`localhost`, `127.0.0.0/8`, `::1`).
pub fn is_loopback_host(host: &str) -> bool {
    let clean = host.trim().trim_start_matches('[').trim_end_matches(']');
    if clean.eq_ignore_ascii_case("localhost") || clean.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return ip.is_loopback();
    }
    false
}

/// Validates a remote download / index URL, forbidding embedded credentials and insecure non-loopback HTTP.
pub fn validate_remote_url(raw: &str, allow_loopback_http: bool) -> Result<Url> {
    let url = Url::parse(raw.trim())
        .map_err(|e| PluginError::InvalidInput(format!("invalid URL `{raw}`: {e}")))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(PluginError::Security(
            "URLs containing embedded userinfo credentials are forbidden".into(),
        ));
    }
    let scheme = url.scheme();
    let host = url
        .host_str()
        .ok_or_else(|| PluginError::InvalidInput("URL missing hostname".into()))?;
    match scheme {
        "https" => Ok(url),
        "http" if allow_loopback_http && is_loopback_host(host) => Ok(url),
        "http" if is_loopback_host(host) => Err(PluginError::Security(format!(
            "plain HTTP is disabled for loopback host `{host}`; HTTPS is required"
        ))),
        "http" => Err(PluginError::Security(format!(
            "insecure HTTP is blocked for non-loopback host `{host}`"
        ))),
        other => Err(PluginError::Security(format!(
            "unsupported remote URL scheme `{other}`"
        ))),
    }
}

/// Matches a target host against a comma-separated `NO_PROXY` specification.
pub fn host_matches_no_proxy(host: &str, no_proxy: &str) -> bool {
    let host_clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if host_clean.is_empty() {
        return false;
    }
    for token in no_proxy.split([',', ';']) {
        let entry = token.trim().to_ascii_lowercase();
        if entry.is_empty() {
            continue;
        }
        if entry == "*" {
            return true;
        }
        let rule_host = entry
            .split(':')
            .next()
            .unwrap_or("")
            .trim_start_matches('.');
        if rule_host.is_empty() {
            continue;
        }
        if host_clean == rule_host {
            return true;
        }
        if host_clean.ends_with(&format!(".{rule_host}")) {
            return true;
        }
    }
    false
}

/// Probes candidate localhost proxy ports concurrently, returning the first `http://127.0.0.1:<port>` that accepts TCP.
pub async fn probe_local_proxy_ports(ports: &[u16], per_port_timeout: Duration) -> Option<String> {
    if ports.is_empty() {
        return None;
    }
    let mut set = tokio::task::JoinSet::new();
    for (idx, &port) in ports.iter().enumerate() {
        set.spawn(async move {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            match tokio::time::timeout(per_port_timeout, TcpStream::connect(addr)).await {
                Ok(Ok(_stream)) => Some((idx, format!("http://127.0.0.1:{port}"))),
                _ => None,
            }
        });
    }
    let mut best: Option<(usize, String)> = None;
    while let Some(res) = set.join_next().await {
        if let Ok(Some((idx, uri))) = res {
            match &best {
                Some((best_idx, _)) if *best_idx <= idx => {}
                _ => best = Some((idx, uri)),
            }
        }
    }
    best.map(|(_, uri)| uri)
}

fn read_env_proxy() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn read_env_no_proxy() -> String {
    for key in ["NO_PROXY", "no_proxy"] {
        if let Ok(val) = std::env::var(key)
            && !val.trim().is_empty()
        {
            return val;
        }
    }
    "127.0.0.1,localhost,::1".into()
}

/// Proxy-aware HTTP(S) and WebSocket client with redirect downgrade protection,
/// proxy auto-detection, direct fallback, and bounded streaming downloads.
#[derive(Clone)]
pub struct ProxyAwareHttpClient {
    #[cfg(test)]
    ignore_env_proxy: bool,
    #[cfg(test)]
    stream_fixtures: Arc<std::sync::Mutex<std::collections::HashMap<String, reqwest::Response>>>,
    #[cfg(feature="provider-fixtures")] offline_ncm:Option<crate::ncm::fixture_media::Media>,
    provider_scope:Option<crate::runtime::official_transport::Provider>,
    #[cfg(any(test,feature="provider-fixtures"))]
    offline_bili:bool,
    #[cfg(any(test,feature="provider-fixtures"))] offline_accounts:Arc<crate::runtime::account_fixture::Accounts>,
    #[cfg(any(test,feature="provider-fixtures"))]
    offline_qishui:bool,
    #[cfg(any(test,feature="provider-fixtures"))] qishui_phone:Arc<crate::runtime::official_qishui_fixture::Phone>,
    config: Arc<RwLock<ProxyConfig>>,
    cached_auto_proxy: Arc<RwLock<Option<String>>>,
    /// When the last local probe found nothing.
    empty_probe_at: Arc<RwLock<Option<Instant>>>,
    direct_client: reqwest::Client,
    media_client: Arc<tokio::sync::OnceCell<reqwest::Client>>,
    proxied_clients: Arc<RwLock<HashMap<String, reqwest::Client>>>,
}

impl std::fmt::Debug for ProxyAwareHttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyAwareHttpClient")
            .finish_non_exhaustive()
    }
}

impl ProxyAwareHttpClient {
    /// In-memory provider responses for the offline acceptance build; never opens a network connection.
    pub(crate) fn uses_offline_fixtures(&self)->bool{
        #[cfg(any(test,feature="provider-fixtures"))]{self.offline_bili}
        #[cfg(not(any(test,feature="provider-fixtures")))]{false}
    }
    #[cfg(any(test,feature="provider-fixtures"))]
    pub(crate) fn for_offline_qishui(mut self)->Self {self.offline_qishui=self.offline_bili;self}
    #[cfg(feature="provider-fixtures")]
    pub fn with_offline_ncm(mut self,root:&std::path::Path)->Self{self.offline_ncm=Some(crate::ncm::fixture_media::Media::new(root));self}
    #[cfg(any(test,feature="provider-fixtures"))]
    pub fn with_offline_bili(mut self)->Self { self.offline_bili=true;self }
    #[cfg(feature="provider-fixtures")]
    pub(crate) fn fixture_qishui_phone(&self,action:&str)->Result<()> {
        if !self.offline_bili{return Err(PluginError::InvalidInput("offline Qishui account fixture is not enabled".into()))}
        self.qishui_phone.advance(action)
    }
    #[cfg(feature="provider-fixtures")]
    pub(crate) fn fixture_qq_phone(&self,action:&str)->Result<()>{
        if !self.offline_bili{return Err(PluginError::InvalidInput("offline account fixture is not enabled".into()))}
        self.offline_accounts.qq.phone(action)
    }
    #[cfg(feature="provider-fixtures")]
    pub(crate) fn qq_fixture_calls(&self)->Vec<String>{self.offline_accounts.qq.trace()}
    #[cfg(feature="provider-fixtures")]
    pub(crate) fn qq_fixture_record(&self,method:&str){if self.offline_bili{self.offline_accounts.qq.record(format!("RPC failed: {method}"))}}
    pub(crate) fn with_provider_scope(mut self,p:crate::runtime::official_transport::Provider)->Self {self.provider_scope=Some(p);self}

    pub fn new(config: ProxyConfig) -> Result<Self> {
        ensure_rustls_crypto_provider();
        let timeout = Duration::from_millis(config.request_timeout_ms.max(1_000));
        let direct_client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .timeout(timeout)
            .build()
            .map_err(|e| {
                PluginError::Network(format!("failed to build direct reqwest client: {e}"))
            })?;

        Ok(Self {
            #[cfg(test)] ignore_env_proxy: false,
            #[cfg(test)] stream_fixtures: Default::default(),
            provider_scope:None,
            #[cfg(feature="provider-fixtures")] offline_ncm:None,
            #[cfg(any(test,feature="provider-fixtures"))] offline_bili:false,
            #[cfg(any(test,feature="provider-fixtures"))] offline_accounts:Default::default(),
            #[cfg(any(test,feature="provider-fixtures"))] offline_qishui:false,
            #[cfg(any(test,feature="provider-fixtures"))] qishui_phone:Default::default(),
            config: Arc::new(RwLock::new(config)),
            cached_auto_proxy: Arc::new(RwLock::new(None)),
            empty_probe_at: Default::default(),
            direct_client,
            media_client: Default::default(),
            proxied_clients: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_test_cdn(mut self, addr: SocketAddr) -> Self {
        // Keep loopback tests independent of the machine's HTTP(S)_PROXY without
        // changing process-wide environment variables used by parallel tests.
        self.ignore_env_proxy = true;
        let direct = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .resolve("cdn.invalid", addr)
            .build()
            .unwrap();
        self.media_client.set(direct).unwrap();
        self
    }

    #[cfg(test)]
    pub(crate) fn fixture_stream(&self,path:&str,response:reqwest::Response) {
        self.stream_fixtures.lock().unwrap().insert(path.to_owned(),response);
    }

    pub(crate) async fn response_reader_lease(&self) -> Duration {
        Duration::from_millis(self.config.read().await.request_timeout_ms.max(1_000))
    }

    pub async fn update_config(&self, config: ProxyConfig) {
        *self.config.write().await = config;
        *self.cached_auto_proxy.write().await = None;
        *self.empty_probe_at.write().await = None;
        self.proxied_clients.write().await.clear();
    }

    /// Resolves the active proxy URL for `target_url`, probing localhost proxy ports if configured.
    pub async fn resolve_proxy_for_url(&self, target_url: &Url) -> Option<String> {
        self.proxy_route(target_url).await.map(|(uri, _)| uri)
    }

    async fn proxy_route(&self, target_url: &Url) -> Option<(String, ProxySource)> {
        let cfg = self.config.read().await.clone();
        if cfg.mode == ProxyMode::Off {
            return None;
        }
        let host = target_url.host_str().unwrap_or("");
        if is_loopback_host(host) {
            return None;
        }
        let no_proxy = cfg.no_proxy.clone().unwrap_or_else(read_env_no_proxy);
        if host_matches_no_proxy(host, &no_proxy) {
            return None;
        }

        if cfg.mode == ProxyMode::Custom {
            return cfg
                .custom_url
                .filter(|u| !u.trim().is_empty())
                .map(|u| (u, ProxySource::Configured));
        }

        let env_proxy = read_env_proxy();
        #[cfg(test)]
        let env_proxy = env_proxy.filter(|_| !self.ignore_env_proxy);
        if let Some(env_proxy) = env_proxy {
            return Some((env_proxy, ProxySource::Configured));
        }

        self.probed_proxy(&cfg).await.map(|u| (u, ProxySource::LocalProbe))
    }

    async fn probed_proxy(&self, cfg: &ProxyConfig) -> Option<String> {
        if let Some(cached) = self.cached_auto_proxy.read().await.clone() {
            return Some(cached);
        }
        if !cfg.auto_probe_local_ports
            || self.empty_probe_at.read().await.is_some_and(|at| at.elapsed() < EMPTY_PROBE_TTL)
        {
            return None;
        }
        let found = probe_local_proxy_ports(&cfg.probe_ports, Duration::from_millis(180)).await;
        *self.empty_probe_at.write().await = found.is_none().then(Instant::now);
        if let Some(uri) = &found {
            *self.cached_auto_proxy.write().await = Some(uri.clone());
        }
        found
    }

    async fn client_for_proxy(&self, proxy_url: Option<&str>) -> Result<reqwest::Client> {
        let Some(p_url) = proxy_url else {
            return Ok(self.direct_client.clone());
        };
        if let Some(existing) = self.proxied_clients.read().await.get(p_url).cloned() {
            return Ok(existing);
        }
        let timeout_ms = self.config.read().await.request_timeout_ms.max(1_000);
        let proxy = Proxy::all(p_url)
            .map_err(|e| PluginError::Network(format!("invalid proxy URL `{p_url}`: {e}")))?;
        let built = reqwest::Client::builder()
            .redirect(Policy::none())
            .proxy(proxy)
            .timeout(Duration::from_millis(timeout_ms))
            .build()
            .map_err(|e| PluginError::Network(format!("failed to build proxied client: {e}")))?;
        self.proxied_clients
            .write()
            .await
            .insert(p_url.to_string(), built.clone());
        Ok(built)
    }

    /// Executes an HTTP request with proxy + direct fallback, blocking HTTPS->HTTP redirect downgrades.
    pub async fn request_safe(
        &self,
        method: Method,
        raw_url: &str,
        headers: &[(String, String)],
        body: Option<Vec<u8>>,
        opts: SafeFetchOptions,
    ) -> Result<SafeHttpResponse> {
        let resp = self
            .send_with_redirects(method, raw_url, headers, body, opts)
            .await?;
        let final_url = resp.url().to_string();
        let status = resp.status().as_u16();
        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let out_headers = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|val| (k.as_str().to_string(), val.to_string()))
            })
            .collect();

        let body_bytes = read_response_bounded(resp, opts.max_bytes).await?;
        Ok(SafeHttpResponse {
            url: final_url,
            status,
            headers: out_headers,
            etag,
            body: body_bytes,
        })
    }

    /// One bounded HTTPS metadata request. The Core adapter, not the HTTP client, checks
    /// the exact CAA-to-archive redirect chain; all other metadata routes reject redirects.
    pub async fn metadata_request(
        &self,
        raw: &str,
        method: Method,
        headers: &[(String, String)],
        body: Option<&[u8]>,
        manual: bool,
    ) -> Result<SafeHttpResponse> {
        let u = validate_remote_url(raw, false)?;
        if u.scheme() != "https"
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err(PluginError::Security(
                "invalid public metadata origin".into(),
            ));
        }
        let r = self.send_once(method, &u, headers, body, None).await?;
        if r.status().is_redirection() && !manual {
            return Err(PluginError::Security("unexpected metadata redirect".into()));
        }
        let status = r.status().as_u16();
        let headers = r
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
            .collect();
        Ok(SafeHttpResponse {
            url: raw.into(),
            status,
            headers,
            etag: None,
            body: read_response_bounded(r, 2 * 1024 * 1024).await?,
        })
    }

    pub async fn get_safe(
        &self,
        raw_url: &str,
        headers: &[(String, String)],
        opts: SafeFetchOptions,
    ) -> Result<SafeHttpResponse> {
        self.request_safe(Method::GET, raw_url, headers, None, opts)
            .await
    }

    /// Opens a streaming HTTP GET response safely (for `.tep` archives or media downloads).
    pub async fn open_safe_stream(
        &self,
        raw_url: &str,
        opts: SafeFetchOptions,
    ) -> Result<Response> {
        let resp = self
            .send_with_redirects(Method::GET, raw_url, &[], None, opts)
            .await?;
        if !resp.status().is_success() {
            return Err(PluginError::Network(format!(
                "streaming GET failed with HTTP {}",
                resp.status().as_u16()
            )));
        }
        Ok(resp)
    }

    /// Direct low-level request dispatch supporting arbitrary HTTP methods and raw headers (used by NCM gateway & JS fetch).
    pub async fn send_once(
        &self,
        method: Method,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
        timeout_override: Option<Duration>,
    ) -> Result<Response> {
        self.dispatch(method, url, headers, body, timeout_override, None).await
    }

    /// The media grant owner checks each URL before calling this. Keep the approved proxy
    /// configuration; direct fallback connects only to addresses returned by the public resolver.
    pub(crate) async fn media_get(
        &self,
        url: &Url,
        headers: &[(String, String)],
        route: &mut MediaRoute,
    ) -> Result<Response> {
        #[cfg(any(test,feature="provider-fixtures"))]
        if self.offline_bili {
            if url.as_str()==crate::runtime::official_qishui_fixture::MEDIA_URL{return crate::runtime::official_qishui_fixture::media(url,headers)}
            return crate::runtime::official_bili_fixture::media(url, headers);
        }
        #[cfg(feature="provider-fixtures")] if let Some(offline)=&self.offline_ncm {return offline.get(url,headers);}

        let direct = self.media_client.get_or_try_init(|| async {
            reqwest::Client::builder().redirect(Policy::none()).no_proxy()
                .dns_resolver(Arc::new(crate::mv_media::MediaDns))
                .connect_timeout(Duration::from_secs(12)).read_timeout(Duration::from_secs(25))
                .build().map_err(|_|PluginError::Network("cannot initialize MV transport".into()))
        }).await?;
        self.dispatch(Method::GET, url, headers, None, None, Some((direct, route))).await
            .map_err(|_|PluginError::Network("MV upstream request failed".into()))
    }

    async fn dispatch(&self, method: Method, url: &Url, headers: &[(String,String)],
        body: Option<&[u8]>, timeout_override: Option<Duration>, media: Option<(&reqwest::Client, &mut MediaRoute)>) -> Result<Response> {
        #[cfg(test)]
        if url.host_str()==Some("stream-test.invalid") {
            return self.stream_fixtures.lock().unwrap().remove(url.path())
                .ok_or_else(||PluginError::NotFound("reference response not registered".into()));
        }
        #[cfg(any(test,feature="provider-fixtures"))]
        if self.offline_bili {
            let fixture=if self.offline_qishui {crate::runtime::official_qishui_fixture::api(&self.qishui_phone,&method,url,headers,body)?}else if let Some(r)=self.offline_accounts.reply(self.provider_scope,url,headers,body)?{r}else{crate::runtime::official_bili_fixture::api(url.as_str(),self.provider_scope,body)?};
            use reqwest::ResponseBuilderExt as _;
            let mut res=http::Response::builder().status(fixture.status).url(url.clone());
            for (k,v) in fixture.headers {res=res.header(k,v);}
            return Ok(res.body(reqwest::Body::from(fixture.body)).map_err(|e|PluginError::InvalidInput(e.to_string()))?.into())
        }
        let (media_direct, attempt) = media.unzip();
        let route = self.proxy_route(url).await.filter(|(_, source)| {
            *source != ProxySource::LocalProbe || attempt.as_deref() != Some(&MediaRoute::SkipProbe)
        });
        let send_via = |client: &reqwest::Client| {
            let mut req = client.request(method.clone(), url.as_str());
            if let Some(t) = timeout_override {
                req = req.timeout(t);
            }
            for (k, v) in headers {
                if let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    req = req.header(hn, hv);
                }
            }
            if let Some(bytes) = body {
                req = req.body(bytes.to_vec());
            }
            req.send()
        };

        if let Some((p_uri, source)) = route {
            let proxied = self.client_for_proxy(Some(&p_uri)).await?;
            match send_via(&proxied).await {
                Ok(r) => {
                    // A probed local port may be an unrelated service or a broken proxy that answers
                    // media requests with its own error page; the public CDN is the authority.
                    let Some(direct) = media_direct.filter(|_| {
                        attempt.as_deref() != Some(&MediaRoute::UsedProbe)
                            && media_retry_direct(source, Some(r.status()))
                    }) else {
                        if source == ProxySource::LocalProbe && let Some(attempt) = attempt {
                            *attempt = MediaRoute::UsedProbe;
                        }
                        return Ok(r);
                    };
                    tracing::debug!(status = r.status().as_u16(), "probed local proxy failed media request, retrying direct");
                    return Ok(send_via(direct).await.unwrap_or(r));
                }
                Err(_) if media_direct.is_some() && !media_retry_direct(source, None) => {
                    return Err(PluginError::Network("configured MV proxy unavailable".into()))
                }
                Err(_) => {
                    tracing::debug!("proxy request failed, retrying direct");
                    *self.cached_auto_proxy.write().await = None;
                }
            }
        }

        let sent = send_via(media_direct.unwrap_or(&self.direct_client)).await;
        if sent.is_err() {
            // The direct route may need a proxy that has started since the last scan.
            *self.empty_probe_at.write().await = None;
        }
        sent.map_err(|error| {let e=if self.provider_scope.is_some() || media_direct.is_some(){error.without_url()}else{error}; PluginError::Network(format!("HTTP request failed: {e}"))})
    }

    pub async fn send_with_redirects(
        &self,
        mut method: Method,
        raw_url: &str,
        headers: &[(String, String)],
        mut body: Option<Vec<u8>>,
        opts: SafeFetchOptions,
    ) -> Result<Response> {
        let mut current = validate_remote_url(raw_url, opts.allow_loopback_http)?;

        // QQ 0.4.7 tests each quality before selecting it. Only the status of its
        // exact, credential-free probe may cross the native audio boundary.
        use crate::runtime::official_transport::Provider;
        if self.provider_scope == Some(Provider::QqMusic)
            && Provider::QqMusic.media(&current)
            && method == Method::GET
            && body.is_none()
            && matches!(headers, [(k, v)] if k.eq_ignore_ascii_case("range") && v == "bytes=0-0")
        {
            use reqwest::ResponseBuilderExt as _;
            let grant = crate::mv_media::GrantedMedia::official_audio(
                self, Provider::QqMusic, &[current.to_string()], "", "Mozilla/5.0",
            )
            .ok_or_else(|| PluginError::Security("invalid QQ audio probe".into()))?;
            let status = grant.probe_status().await
                .map_err(|_| PluginError::Network("QQ audio unavailable".into()))?;
            return http::Response::builder().url(current).status(status)
                .body(reqwest::Body::default()).map(Into::into)
                .map_err(|e| PluginError::Runtime(e.to_string()));
        }

        for hop in 0..=opts.max_redirects {
            if self.provider_scope.is_some_and(|p|!p.api(&current)) {
                return Err(PluginError::Security("API destination outside the provider grant".into()))
            }
            let resp = self
                .send_once(method.clone(), &current, headers, body.as_deref(), None)
                .await?;

            let status = resp.status();
            // 304 is the response to a conditional GET, not a redirect.
            if matches!(status.as_u16(), 301..=303 | 307 | 308) {
                if hop >= opts.max_redirects {
                    return Err(PluginError::Security(format!(
                        "exceeded max redirects ({})",
                        opts.max_redirects
                    )));
                }
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        PluginError::Network("redirect response missing Location header".into())
                    })?;
                let next = current.join(loc).map_err(|e| {
                    PluginError::InvalidInput(format!("invalid redirect target `{loc}`: {e}"))
                })?;

                if current.scheme() == "https" && next.scheme() == "http" {
                    return Err(PluginError::Security(format!(
                        "blocked insecure HTTPS -> HTTP redirect downgrade to `{next}`"
                    )));
                }
                let validated_next = validate_remote_url(next.as_str(), opts.allow_loopback_http)?;
                if matches!(status.as_u16(), 301..=303) {
                    method = Method::GET;
                    body = None;
                }
                // Official API calls can carry cookies, signing headers and device or OAuth data.
                // Do not carry any of them across origins, including a different allowed API.
                if self.provider_scope.is_some() && current.origin()!=validated_next.origin() {
                    return Err(PluginError::Security("cross-origin provider API redirect denied".into()));
                }
                current = validated_next;
                continue;
            }

            return Ok(resp);
        }

        Err(PluginError::Security("redirect loop detected".into()))
    }

    /// Connects a WebSocket stream (`ws://` or `wss://`), tunneling through HTTP `CONNECT` when an active proxy applies.
    pub async fn connect_websocket(
        &self,
        ws_url: &str,
        extra_headers: &[(String, String)],
    ) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
        let _qq_qr=crate::runtime::official_qq::qr_socket(self.provider_scope,ws_url,extra_headers)?;
        #[cfg(any(test,feature="provider-fixtures"))] if self.offline_bili {
            if _qq_qr{return self.offline_accounts.qq.connect().await;}
            return Err(PluginError::Security("offline fixture has no WebSocket transport".into()))
        }

        ensure_rustls_crypto_provider();
        let parsed = Url::parse(ws_url.trim()).map_err(|e| {
            PluginError::InvalidInput(format!("invalid WebSocket URL `{ws_url}`: {e}"))
        })?;
        let scheme = parsed.scheme();
        if scheme != "ws" && scheme != "wss" {
            return Err(PluginError::Security(format!(
                "unsupported WebSocket scheme `{scheme}`"
            )));
        }

        let mut request = ws_url
            .into_client_request()
            .map_err(|e| PluginError::InvalidInput(format!("invalid WebSocket request: {e}")))?;
        for (k, v) in extra_headers {
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                request.headers_mut().insert(hn, hv);
            }
        }

        if let Some(proxy_uri) = self.resolve_proxy_for_url(&parsed).await
            && let Ok(proxy_parsed) = Url::parse(&proxy_uri)
            && matches!(proxy_parsed.scheme(), "http" | "https")
        {
            match connect_ws_via_http_connect(&proxy_parsed, &parsed, request.clone()).await {
                Ok((stream, _resp)) => return Ok(stream),
                Err(err) => {
                    tracing::debug!(error = %err, "WebSocket proxy CONNECT failed, falling back direct");
                }
            }
        }

        let (stream, _resp) = connect_async(request)
            .await
            .map_err(|e| PluginError::Network(format!("WebSocket connect failed: {e}")))?;
        Ok(stream)
    }
}

async fn connect_ws_via_http_connect(
    proxy_url: &Url,
    target_url: &Url,
    ws_request: tungstenite::handshake::client::Request,
) -> Result<(
    WebSocketStream<MaybeTlsStream<TcpStream>>,
    tungstenite::handshake::client::Response,
)> {
    let proxy_host = proxy_url
        .host_str()
        .ok_or_else(|| PluginError::Network("proxy URL missing host".into()))?;
    let proxy_port = proxy_url.port_or_known_default().unwrap_or(8080);

    let target_host = target_url
        .host_str()
        .ok_or_else(|| PluginError::InvalidInput("WebSocket URL missing host".into()))?;
    let target_port = target_url.port().unwrap_or_else(|| {
        if target_url.scheme() == "wss" {
            443
        } else {
            80
        }
    });

    let mut tcp = TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|e| PluginError::Network(format!("proxy TCP connect failed: {e}")))?;

    let mut connect_req = format!(
        "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\n"
    );
    if !proxy_url.username().is_empty() || proxy_url.password().is_some() {
        let creds = format!(
            "{}:{}",
            proxy_url.username(),
            proxy_url.password().unwrap_or("")
        );
        connect_req.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            B64.encode(creds.as_bytes())
        ));
    }
    connect_req.push_str("Proxy-Connection: Keep-Alive\r\n\r\n");

    tcp.write_all(connect_req.as_bytes())
        .await
        .map_err(|e| PluginError::Network(format!("proxy CONNECT write failed: {e}")))?;

    let mut header_buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        if header_buf.len() >= 16 * 1024 {
            return Err(PluginError::Network(
                "proxy CONNECT response header too large".into(),
            ));
        }
        let n = tcp
            .read(&mut byte)
            .await
            .map_err(|e| PluginError::Network(format!("proxy CONNECT read failed: {e}")))?;
        if n == 0 {
            return Err(PluginError::Network(
                "proxy closed connection during CONNECT".into(),
            ));
        }
        header_buf.push(byte[0]);
        if header_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header_str = String::from_utf8_lossy(&header_buf);
    let status_line = header_str.lines().next().unwrap_or("");
    let ok = status_line
        .split_whitespace()
        .nth(1)
        .is_some_and(|code| code == "200");
    if !ok {
        return Err(PluginError::Network(format!(
            "proxy CONNECT rejected tunnel: {status_line}"
        )));
    }

    client_async_tls(ws_request, tcp)
        .await
        .map_err(|e| PluginError::Network(format!("WebSocket handshake over proxy failed: {e}")))
}

/// Reads an HTTP response body into memory with strict maximum byte enforcement.
pub async fn read_response_bounded(resp: Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(cl) = resp.content_length()
        && cl as usize > max_bytes
    {
        return Err(PluginError::Security(format!(
            "HTTP response Content-Length {cl} exceeds limit {max_bytes}"
        )));
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res
            .map_err(|e| PluginError::Network(format!("failed reading HTTP body stream: {e}")))?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(PluginError::Security(format!(
                "HTTP response body exceeded max {max_bytes} bytes"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Streams a `reqwest::Response` to `dest_file`, enforcing `max_bytes` and returning `(bytes, sha256_hex)`.
pub async fn read_stream_bounded_to_file(
    resp: Response,
    dest_file: &Path,
    max_bytes: u64,
) -> Result<(u64, String)> {
    if let Some(cl) = resp.content_length()
        && cl > max_bytes
    {
        return Err(PluginError::Security(format!(
            "download Content-Length {cl} exceeds limit {max_bytes}"
        )));
    }
    let mut tmp = dest_file.as_os_str().to_os_string();
    tmp.push(format!(".part-{}", uuid::Uuid::new_v4()));
    let tmp_path = Path::new(&tmp).to_path_buf();

    struct PartCleanup<'a> {
        path: &'a Path,
        armed: bool,
    }
    impl Drop for PartCleanup<'_> {
        fn drop(&mut self) {
            if self.armed {
                let _ = std::fs::remove_file(self.path);
            }
        }
    }

    let mut file = File::create(&tmp_path)?;
    let mut part_cleanup = PartCleanup {
        path: &tmp_path,
        armed: true,
    };
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk =
            chunk_res.map_err(|e| PluginError::Network(format!("stream download failed: {e}")))?;
        total = total.saturating_add(chunk.len() as u64);
        if total > max_bytes {
            drop(file);
            return Err(PluginError::Security(format!(
                "stream download exceeded max {max_bytes} bytes"
            )));
        }
        hasher.update(&chunk);
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
    drop(file);

    if dest_file.exists() {
        let _ = std::fs::remove_file(dest_file);
    }
    std::fs::rename(&tmp_path, dest_file)?;
    part_cleanup.armed = false;

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok((total, hex))
}

#[cfg(test)]
mod tests {
    use super::{EMPTY_PROBE_TTL, ProxyAwareHttpClient, ProxyConfig, ProxySource, media_retry_direct};
    use reqwest::StatusCode;
    use std::time::Instant;

    #[tokio::test]
    async fn empty_local_probe_is_reused_until_it_expires_or_settings_change() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let cfg = ProxyConfig { probe_ports: vec![addr.port()], ..Default::default() };
        let http = ProxyAwareHttpClient::new(cfg.clone()).unwrap();
        assert_eq!(http.probed_proxy(&cfg).await, None);

        // A proxy that appears now would be found by any new scan.
        let _listener = tokio::net::TcpListener::bind(addr).await.unwrap();
        for _ in 0..20 {
            assert_eq!(http.probed_proxy(&cfg).await, None, "each request scanned again");
        }

        let found = Some(format!("http://{addr}"));
        *http.empty_probe_at.write().await = Instant::now().checked_sub(EMPTY_PROBE_TTL);
        assert_eq!(http.probed_proxy(&cfg).await, found);

        *http.cached_auto_proxy.write().await = None;
        *http.empty_probe_at.write().await = Some(Instant::now());
        assert_eq!(http.probed_proxy(&cfg).await, None);
        http.update_config(cfg.clone()).await;
        assert_eq!(http.probed_proxy(&cfg).await, found);
    }

    #[test]
    fn only_probed_local_proxies_yield_failed_media_to_direct() {
        for status in [StatusCode::INTERNAL_SERVER_ERROR, StatusCode::BAD_GATEWAY, StatusCode::FORBIDDEN, StatusCode::PROXY_AUTHENTICATION_REQUIRED] {
            assert!(media_retry_direct(ProxySource::LocalProbe, Some(status)), "{status}");
            assert!(!media_retry_direct(ProxySource::Configured, Some(status)), "{status}");
        }
        assert!(media_retry_direct(ProxySource::LocalProbe, None));
        assert!(!media_retry_direct(ProxySource::Configured, None));
        for status in [StatusCode::OK, StatusCode::PARTIAL_CONTENT, StatusCode::FOUND] {
            assert!(!media_retry_direct(ProxySource::LocalProbe, Some(status)), "{status}");
        }
    }
}
