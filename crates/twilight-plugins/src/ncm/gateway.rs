//! Pure-Rust NetEase Cloud Music API Gateway covering WEAPI, EAPI, XEAPI, LINUXAPI,
//! raw lossless cookie management (`+`-safe), anonymous visitor cookies, QR PNG login,
//! NCBL v3 scrobble uploads, and all 55+ routes consumed by `ncm-provider`.

use crate::error::{PluginError, Result};
use crate::ncm::crypto::{
    cloudmusic_dll_encode_id, eapi, eapi_res_decrypt, generate_device_id, hex_md5, linuxapi,
    render_qr_png_data_uri, weapi, xeapi_decrypt_response, xeapi_encrypt_with_server_key,
    xeapi_sign,
};
use crate::ncm::ncbl::{ScrobbleNcblRequest, build_listening_logs, build_ncbl_multipart_body};
use crate::proxy::{ProxyAwareHttpClient, read_response_bounded};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use url::Url;

pub const DEFAULT_NCM_DOMAIN: &str = "https://music.163.com";
pub const DEFAULT_NCM_API_DOMAIN: &str = "https://interface.music.163.com";
pub const DEFAULT_NCM_XEAPI_DOMAIN: &str = "https://interface3.music.163.com";
pub const DEFAULT_NCM_CLIENTLOG_DOMAIN: &str = "https://clientlog3.music.163.com";
pub const DEFAULT_NCM_NOS_UPLOAD_DOMAIN: &str = "http://45.127.129.8";
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const MAX_API_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct NcmRequestOptions {
    pub no_cookie: bool,
    pub user_agent: Option<String>,
    pub explicit_crypto: Option<NcmCryptoMode>,
}

tokio::task_local! {
    static NCM_ACTIVE_REQ_OPTS: NcmRequestOptions;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcmCryptoMode {
    Weapi,
    Eapi,
    LinuxApi,
    Xeapi,
    Plain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmGatewayConfig {
    pub domain: String,
    pub api_domain: String,
    pub xeapi_domain: String,
    pub clientlog_domain: String,
    pub nos_upload_domain: String,
    pub allow_loopback_http: bool,
    pub os: String,
    pub app_ver: String,
}

impl Default for NcmGatewayConfig {
    fn default() -> Self {
        Self {
            domain: DEFAULT_NCM_DOMAIN.into(),
            api_domain: DEFAULT_NCM_API_DOMAIN.into(),
            xeapi_domain: DEFAULT_NCM_XEAPI_DOMAIN.into(),
            clientlog_domain: DEFAULT_NCM_CLIENTLOG_DOMAIN.into(),
            nos_upload_domain: DEFAULT_NCM_NOS_UPLOAD_DOMAIN.into(),
            allow_loopback_http: false,
            os: "pc".into(),
            app_ver: "3.1.3.203419".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmGatewayResponse {
    pub status: u16,
    pub body: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cookie: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct XeapiSessionState {
    server_pub_raw: Option<[u8; 32]>,
    sk: String,
    sess_id: String,
    version: String,
}

/// Pure-Rust replacement for `@neteasecloudmusicapienhanced/api`, directly backing `ncm-provider` and core NCM services.
#[derive(Clone)]
pub struct PureRustNcmGateway {
    http: ProxyAwareHttpClient,
    pub(crate) song_cache: Option<super::cache::NcmSongCache>,
    config: NcmGatewayConfig,
    anonymous_cookie: Arc<RwLock<Option<String>>>,
    device_id: Arc<RwLock<String>>,
    xeapi_state: Arc<RwLock<XeapiSessionState>>,
}

impl PureRustNcmGateway {
    pub fn new(http: ProxyAwareHttpClient, config: NcmGatewayConfig) -> Self {
        Self {
            http,
            song_cache: None,
            config,
            anonymous_cookie: Arc::new(RwLock::new(None)),
            device_id: Arc::new(RwLock::new(generate_device_id())),
            xeapi_state: Arc::new(RwLock::new(XeapiSessionState::default())),
        }
    }

    /// Share the host's managed cache, including pending timers, across plugin runtimes.
    pub fn with_song_cache(mut self, cache: super::cache::NcmSongCache) -> Self {
        self.song_cache = Some(cache);
        self
    }

    pub fn config(&self) -> &NcmGatewayConfig {
        &self.config
    }

    pub fn http_client(&self) -> &ProxyAwareHttpClient {
        &self.http
    }

    pub async fn set_anonymous_cookie(&self, cookie: String) {
        *self.anonymous_cookie.write().await = Some(cookie);
    }

    pub async fn device_id(&self) -> String {
        self.device_id.read().await.clone()
    }

    /// Parses cookies WITHOUT URL-decoding values (`+`, `/`, `=` in `MUSIC_U` stay untouched).
    pub fn parse_raw_cookie_map(raw: &str) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for segment in raw.split(';') {
            let trimmed = segment.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                if !key.is_empty() {
                    map.insert(key.to_string(), val.to_string());
                }
            }
        }
        map
    }

    pub fn format_cookie_header(map: &BTreeMap<String, String>) -> String {
        map.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Executes a normalized NCM gateway route matching NetEase Enhanced API 4.36.1 signatures.
    pub async fn invoke(&self, route: &str, params: &Value) -> Result<NcmGatewayResponse> {
        let normalized_route = normalize_route_name(route);
        let query = params.as_object().cloned().unwrap_or_default();
        let no_cookie = bool_param(&query, "noCookie", false);
        let raw_cookie = if no_cookie {
            String::new()
        } else {
            query
                .get("cookie")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };

        let explicit_crypto = query.get("crypto").and_then(Value::as_str).and_then(|s| {
            match s.trim().to_ascii_lowercase().as_str() {
                "weapi" => Some(NcmCryptoMode::Weapi),
                "eapi" => Some(NcmCryptoMode::Eapi),
                "linuxapi" => Some(NcmCryptoMode::LinuxApi),
                "xeapi" => Some(NcmCryptoMode::Xeapi),
                _ => None,
            }
        });

        let req_opts = NcmRequestOptions {
            no_cookie,
            user_agent: str_opt(&query, "ua"),
            explicit_crypto,
        };

        NCM_ACTIVE_REQ_OPTS
            .scope(req_opts, async move {
                self.invoke_scoped(&normalized_route, &query, &raw_cookie, explicit_crypto)
                    .await
            })
            .await
    }

    async fn invoke_scoped(
        &self,
        normalized_route: &str,
        query: &Map<String, Value>,
        raw_cookie: &str,
        explicit_crypto: Option<NcmCryptoMode>,
    ) -> Result<NcmGatewayResponse> {
        let query = query.clone();
        let raw_cookie = raw_cookie.to_string();
        match normalized_route {
            "/login/qr/key" => {
                let data = serde_json::json!({ "type": 1 });
                let mut resp = self
                    .dispatch_api(
                        "/weapi/login/qrcode/unikey",
                        &data,
                        &raw_cookie,
                        NcmCryptoMode::Weapi,
                    )
                    .await?;
                let unikey = resp
                    .body
                    .get("unikey")
                    .or_else(|| resp.body.pointer("/data/unikey"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let code = resp.body.get("code").and_then(Value::as_i64).unwrap_or(200);
                resp.body = serde_json::json!({
                    "code": code,
                    "data": {
                        "code": code,
                        "unikey": unikey,
                    },
                    "unikey": unikey,
                });
                Ok(resp)
            }
            "/login/qr/create" => {
                let key = str_param(&query, "key")?;
                let qrurl = format!("https://music.163.com/login?codekey={key}");
                let want_img = bool_param(&query, "qrimg", false);
                let qrimg = if want_img {
                    Some(render_qr_png_data_uri(&qrurl, 6)?)
                } else {
                    None
                };
                Ok(NcmGatewayResponse {
                    status: 200,
                    body: serde_json::json!({
                        "code": 200,
                        "data": {
                            "qrurl": qrurl,
                            "qrimg": qrimg.unwrap_or_default(),
                        }
                    }),
                    cookie: Vec::new(),
                })
            }
            "/login/qr/check" => {
                let key = str_param(&query, "key")?;
                let data = serde_json::json!({ "key": key, "type": 1 });
                self.dispatch_api(
                    "/weapi/login/qrcode/client/login",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/login/status" => {
                self.dispatch_api(
                    "/weapi/w/nuser/account/get",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/login/cellphone" => {
                let phone = str_param(&query, "phone")?;
                let countrycode = str_opt(&query, "countrycode").unwrap_or_else(|| "86".into());
                let password_md5 = str_opt(&query, "md5_password")
                    .or_else(|| str_opt(&query, "password").map(|p| hex_md5(p.as_bytes())))
                    .unwrap_or_default();
                let mut payload = Map::new();
                payload.insert("phone".into(), Value::String(phone));
                payload.insert("countrycode".into(), Value::String(countrycode));
                payload.insert("rememberLogin".into(), Value::String("true".into()));
                if let Some(captcha) = str_opt(&query, "captcha") {
                    payload.insert("captcha".into(), Value::String(captcha));
                } else {
                    payload.insert("password".into(), Value::String(password_md5));
                }
                self.dispatch_api(
                    "/weapi/login/cellphone",
                    &Value::Object(payload),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/login" => {
                let email = str_param(&query, "email")?;
                let password_md5 = str_opt(&query, "md5_password")
                    .or_else(|| str_opt(&query, "password").map(|p| hex_md5(p.as_bytes())))
                    .unwrap_or_default();
                let data = serde_json::json!({
                    "username": email,
                    "password": password_md5,
                    "rememberLogin": "true"
                });
                self.dispatch_api("/weapi/login", &data, &raw_cookie, NcmCryptoMode::Weapi)
                    .await
            }
            "/captcha/sent" => {
                let data = serde_json::json!({
                    "ctcode": str_opt(&query, "ctcode").unwrap_or_else(|| "86".into()),
                    "cellphone": str_param(&query, "phone")?,
                });
                self.dispatch_api(
                    "/weapi/sms/captcha/sent",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/register/anonimous" => {
                let dev_id = self.device_id().await;
                let username = cloudmusic_dll_encode_id(&dev_id);
                let data = serde_json::json!({ "username": username });
                let resp = self
                    .dispatch_api(
                        "/api/register/anonimous",
                        &data,
                        &raw_cookie,
                        explicit_crypto.unwrap_or(NcmCryptoMode::Weapi),
                    )
                    .await?;
                if !resp.cookie.is_empty() {
                    let joined = resp.cookie.join("; ");
                    self.set_anonymous_cookie(joined).await;
                }
                Ok(resp)
            }
            "/user/detail" => {
                let uid = str_param(&query, "uid")?;
                self.dispatch_api(
                    &format!("/weapi/v1/user/detail/{uid}"),
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/user/playlist" => {
                let data = serde_json::json!({
                    "uid": str_param(&query, "uid")?,
                    "limit": int_param(&query, "limit", 30),
                    "offset": int_param(&query, "offset", 0),
                    "includeVideo": true,
                });
                self.dispatch_api(
                    "/weapi/user/playlist",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/user/record" => {
                let data = serde_json::json!({
                    "uid": str_param(&query, "uid")?,
                    "type": int_param(&query, "type", 0),
                });
                self.dispatch_api(
                    "/weapi/v1/play/record",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/record/recent/song" => {
                let data = serde_json::json!({ "limit": int_param(&query, "limit", 100) });
                self.dispatch_api(
                    "/weapi/play-record/song/list",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/user/cloud" => {
                let data = serde_json::json!({
                    "limit": int_param(&query, "limit", 30),
                    "offset": int_param(&query, "offset", 0),
                });
                self.dispatch_api(
                    "/weapi/v1/cloud/get",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/user/followeds" => {
                let uid = str_param(&query, "uid")?;
                let data = serde_json::json!({
                    "userId": uid,
                    "time": "0",
                    "limit": int_param(&query, "limit", 30),
                    "offset": int_param(&query, "offset", 0),
                    "getcounts": "true",
                });
                self.dispatch_api(
                    &format!("/eapi/user/getfolloweds/{uid}"),
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Eapi,
                )
                .await
            }
            "/playlist/detail" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "n": 100_000,
                    "s": int_param(&query, "s", 8),
                });
                self.dispatch_api(
                    "/weapi/v6/playlist/detail",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/playlist/track/all" => {
                let limit = int_param(&query, "limit", 1000).max(0) as usize;
                let offset = int_param(&query, "offset", 0).max(0) as usize;
                let detail = self
                    .dispatch_api(
                        "/weapi/v6/playlist/detail",
                        &serde_json::json!({ "id": str_param(&query, "id")?, "n": 100_000, "s": 8 }),
                        &raw_cookie,
                        NcmCryptoMode::Weapi,
                    )
                    .await?;
                let track_ids: Vec<String> = detail
                    .body
                    .pointer("/playlist/trackIds")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .skip(offset)
                            .take(limit)
                            .filter_map(|it| it.get("id").map(value_as_id_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if track_ids.is_empty() {
                    return Ok(NcmGatewayResponse {
                        status: 200,
                        body: serde_json::json!({ "code": 200, "songs": [], "privileges": [] }),
                        cookie: detail.cookie,
                    });
                }
                self.fetch_song_details_chunked(&track_ids, &raw_cookie)
                    .await
            }
            "/playlist/tracks" => {
                let op = str_param(&query, "op")?;
                let pid = str_param(&query, "pid")?;
                let tracks = str_param(&query, "tracks")?;
                let ids: Vec<String> = tracks
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                let data = serde_json::json!({
                    "op": op,
                    "pid": pid,
                    "trackIds": serde_json::to_string(&ids)?,
                    "imme": "true",
                });
                self.dispatch_api(
                    "/weapi/playlist/manipulate/tracks",
                    &data,
                    &raw_cookie,
                    // The bundled playlist_tracks module uses the Enhanced API's default EAPI.
                    // The dispatcher maps the route prefix to the chosen protocol.
                    NcmCryptoMode::Eapi,
                )
                .await
            }
            "/playlist/create" => {
                let data = serde_json::json!({
                    "name": str_param(&query, "name")?,
                    "privacy": int_param(&query, "privacy", 0),
                    "type": str_opt(&query, "type").unwrap_or_else(|| "NORMAL".into()),
                });
                self.dispatch_api(
                    "/weapi/playlist/create",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/playlist/delete" => {
                let ids = format!("[{}]", str_param(&query, "id")?);
                let data = serde_json::json!({ "ids": ids });
                self.dispatch_api(
                    "/weapi/playlist/remove",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/playlist/subscribe" => {
                let t = int_param(&query, "t", 1);
                let action = if t == 1 { "subscribe" } else { "unsubscribe" };
                let data = serde_json::json!({ "id": str_param(&query, "id")? });
                self.dispatch_api(
                    &format!("/weapi/playlist/{action}"),
                    &data,
                    &raw_cookie,
                    if t == 2 {NcmCryptoMode::Eapi} else {NcmCryptoMode::Weapi},
                )
                .await
            }
            "/playlist/catlist" => {
                self.dispatch_api(
                    "/weapi/playlist/catalogue",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/playlist/hot" => {
                self.dispatch_api(
                    "/weapi/playlist/hottags",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/top/playlist" => {
                let data = serde_json::json!({
                    "cat": str_opt(&query, "cat").unwrap_or_else(|| "全部".into()),
                    "order": str_opt(&query, "order").unwrap_or_else(|| "hot".into()),
                    "limit": int_param(&query, "limit", 50),
                    "offset": int_param(&query, "offset", 0),
                    "total": true,
                });
                self.dispatch_api(
                    "/weapi/playlist/list",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/top/playlist/highquality" => {
                let data = serde_json::json!({
                    "cat": str_opt(&query, "cat").unwrap_or_else(|| "全部".into()),
                    "limit": int_param(&query, "limit", 50),
                    "lasttime": int_param(&query, "before", 0),
                    "total": true,
                });
                self.dispatch_api(
                    "/weapi/playlist/highquality/list",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/toplist/detail" => {
                self.dispatch_api(
                    "/weapi/toplist/detail",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/recommend/resource" => {
                self.dispatch_api(
                    "/weapi/v1/discovery/recommend/resource",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/recommend/songs" => {
                self.dispatch_api(
                    "/weapi/v3/discovery/recommend/songs",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/personal_fm" => {
                self.dispatch_api(
                    "/weapi/v1/radio/get",
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/personal/fm/mode" => {
                let mut data = serde_json::json!({
                    "mode": str_param(&query, "mode")?,
                    "limit": int_param(&query, "limit", 3),
                });
                if let Some(sub) = str_opt(&query, "submode") {
                    data["subMode"] = Value::String(sub);
                }
                self.dispatch_api(
                    "/eapi/v1/radio/get",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/playmode/intelligence/list" => {
                let data = serde_json::json!({
                    "songId": str_param(&query, "id")?,
                    "playlistId": str_param(&query, "pid")?,
                    "type": "fromPlayOne",
                    "startMusicId": str_opt(&query, "sid").unwrap_or_else(|| str_opt(&query, "id").unwrap_or_default()),
                    "count": int_param(&query, "count", 1),
                });
                self.dispatch_api(
                    "/weapi/playmode/intelligence/list",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/cloudsearch" => {
                let data = serde_json::json!({
                    "s": str_param(&query, "keywords")?,
                    "type": int_param(&query, "type", 1),
                    "limit": int_param(&query, "limit", 30),
                    "offset": int_param(&query, "offset", 0),
                    "total": true,
                });
                let response = self.dispatch_api(
                    "/weapi/cloudsearch/get/web",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                ).await?;
                if matches!(response.body.get("code").and_then(Value::as_i64), Some(50000005)) {
                    // The WEAPI cloudsearch endpoint rejects anonymous metadata traffic with
                    // 50000005, while the public form endpoint serves the same read-only data.
                    self.dispatch_api(
                        "/api/search/get/web",
                        &data,
                        &raw_cookie,
                        NcmCryptoMode::Plain,
                    ).await
                } else {
                    Ok(response)
                }
            }
            "/song/detail" => {
                let ids_raw = str_param(&query, "ids")?;
                let ids: Vec<String> = ids_raw
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                self.fetch_song_details_chunked(&ids, &raw_cookie).await
            }
            "/song/url" => {
                let id_raw = str_param(&query, "id")?;
                let ids: Vec<i64> = id_raw
                    .split(',')
                    .filter_map(|s| s.trim().parse::<i64>().ok())
                    .collect();
                let data = serde_json::json!({
                    "ids": serde_json::to_string(&ids)?,
                    "br": int_param(&query, "br", 999_000),
                });
                self.dispatch_api(
                    "/eapi/song/enhance/player/url",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/song/url/v1" => {
                let id_raw = str_param(&query, "id")?;
                let ids: Vec<String> = id_raw
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                let level = str_opt(&query, "level").unwrap_or_else(|| "exhigh".into());
                let mut data = serde_json::json!({
                    "ids": serde_json::to_string(&ids)?,
                    "level": level,
                    "encodeType": "flac",
                });
                if level == "sky" {
                    data["immerseType"] = Value::String("c51".into());
                }
                self.dispatch_api(
                    "/eapi/song/enhance/player/url/v1",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/song/url/match" => {
                let data = serde_json::json!({
                    "ids": serde_json::to_string(&vec![str_param(&query, "id")?])?,
                    "level": str_opt(&query, "level").unwrap_or_else(|| "exhigh".into()),
                    "encodeType": "flac",
                });
                self.dispatch_api(
                    "/eapi/song/enhance/player/url/v1",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/song/cloud/download" if !query.contains_key("br") => self.dispatch_api("/eapi/cloud/dowonload",&serde_json::json!({"songId":str_param(&query,"id")?}),&raw_cookie,NcmCryptoMode::Eapi).await,
            "/song/cloud/download" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "br": int_param(&query, "br", 999_000),
                });
                self.dispatch_api(
                    "/weapi/song/enhance/download/url/v1",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/lyric" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "tv": -1,
                    "lv": -1,
                    "rv": -1,
                    "kv": -1,
                    "_nmclfl": 1,
                });
                self.dispatch_api(
                    "/eapi/song/lyric",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/lyric/new" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "cp": false,
                    "tv": 0,
                    "lv": 0,
                    "rv": 0,
                    "kv": 0,
                    "yv": 0,
                    "ytv": 0,
                    "yrv": 0,
                });
                self.dispatch_api(
                    "/eapi/song/lyric/v1",
                    &data,
                    &raw_cookie,
                    explicit_crypto.unwrap_or(NcmCryptoMode::Eapi),
                )
                .await
            }
            "/album" => {
                let id = str_param(&query, "id")?;
                self.dispatch_api(
                    &format!("/weapi/v1/album/{id}"),
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/album/sublist" => {
                let data = serde_json::json!({
                    "limit": int_param(&query, "limit", 25),
                    "offset": int_param(&query, "offset", 0),
                    "total": true,
                });
                self.dispatch_api(
                    "/weapi/album/sublist",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artist/album" => {
                let id = str_param(&query, "id")?;
                let data = serde_json::json!({
                    "limit": int_param(&query, "limit", 30),
                    "offset": int_param(&query, "offset", 0),
                    "total": true,
                });
                self.dispatch_api(
                    &format!("/weapi/artist/albums/{id}"),
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artist/desc" => {
                let data = serde_json::json!({ "id": str_param(&query, "id")? });
                self.dispatch_api(
                    "/weapi/artist/introduction",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artist/detail" => {
                let data = serde_json::json!({ "id": str_param(&query, "id")? });
                self.dispatch_api(
                    "/eapi/artist/head/info/get",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Eapi,
                )
                .await
            }
            "/artist/detail/dynamic" => {
                let data = serde_json::json!({ "id": str_param(&query, "id")? });
                self.dispatch_api(
                    "/eapi/artist/detail/dynamic",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Eapi,
                )
                .await
            }
            "/artist/songs" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "private_cloud": "true",
                    "work_type": 1,
                    "order": str_opt(&query, "order").unwrap_or_else(|| "hot".into()),
                    "offset": int_param(&query, "offset", 0),
                    "limit": int_param(&query, "limit", 100),
                });
                self.dispatch_api(
                    "/eapi/v1/artist/songs",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Eapi,
                )
                .await
            }
            "/artist/sub" => {
                let action = if int_param(&query, "t", 1) == 1 {
                    "sub"
                } else {
                    "unsub"
                };
                let data = serde_json::json!({
                    "artistId": str_param(&query, "id")?,
                    "artistIds": format!("[{}]", str_param(&query, "id")?),
                });
                self.dispatch_api(
                    &format!("/weapi/artist/{action}"),
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artist/sublist" => {
                let data = serde_json::json!({
                    "limit": int_param(&query, "limit", 25),
                    "offset": int_param(&query, "offset", 0),
                    "total": true,
                });
                self.dispatch_api(
                    "/weapi/artist/sublist",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artist/top/song" => {
                let data = serde_json::json!({ "id": str_param(&query, "id")? });
                self.dispatch_api(
                    "/weapi/artist/top/song",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/artists" => {
                let id = str_param(&query, "id")?;
                self.dispatch_api(
                    &format!("/weapi/v1/artist/{id}"),
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/like" => {
                let data = serde_json::json!({
                    "alg": "itembased",
                    "trackId": str_param(&query, "id")?,
                    "like": bool_param(&query, "like", true),
                    "time": "3",
                });
                self.dispatch_api(
                    "/weapi/radio/like",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/likelist" => {
                let data = serde_json::json!({ "uid": str_param(&query, "uid")? });
                self.dispatch_api(
                    "/weapi/song/like/get",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/follow" => {
                let uid = str_param(&query, "id")?;
                let action = if int_param(&query, "t", 1) == 1 {
                    "follow"
                } else {
                    "delfollow"
                };
                self.dispatch_api(
                    &format!("/weapi/user/{action}/{uid}"),
                    &serde_json::json!({}),
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/mv/url" => {
                let data = serde_json::json!({
                    "id": str_param(&query, "id")?,
                    "r": int_param(&query, "r", 1080),
                });
                self.dispatch_api(
                    "/weapi/song/enhance/play/mv/url",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/cloud/upload/token" if query.contains_key("fileSize") => super::cloud_provider_routes::prepare(self,&query,&raw_cookie).await,
            "/cloud/upload/token" => {
                let data = serde_json::json!({
                    "bucket": str_opt(&query, "bucket").unwrap_or_else(|| "jd-musicrep-privatecloud-audio-public".into()),
                    "ext": str_opt(&query, "ext").unwrap_or_else(|| "mp3".into()),
                    "filename": str_param(&query, "filename")?,
                    "local": false,
                    "nos_product": 3,
                    "type": "audio",
                    "md5": str_param(&query, "md5")?,
                });
                self.dispatch_api(
                    "/weapi/nos/token/alloc",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/cloud/upload/complete" if query.contains_key("songId") => super::cloud_provider_routes::complete(self,&query,&raw_cookie).await,
            "/cloud/upload/complete" => {
                let data = serde_json::json!({
                    "md5": str_param(&query, "md5")?,
                    "songid": str_param(&query, "songid")?,
                    "filename": str_param(&query, "filename")?,
                    "song": str_opt(&query, "song").unwrap_or_else(|| "Unknown".into()),
                    "album": str_opt(&query, "album").unwrap_or_else(|| "Unknown".into()),
                    "artist": str_opt(&query, "artist").unwrap_or_else(|| "Unknown".into()),
                    "bitrate": int_param(&query, "bitrate", 128).to_string(),
                    "resourceId": str_param(&query, "resourceId")?,
                });
                self.dispatch_api(
                    "/weapi/upload/cloud/info/v2",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/cloud/pub" => {
                let data = serde_json::json!({ "songid": str_param(&query, "songid")? });
                self.dispatch_api(
                    "/weapi/cloud/pub/v2",
                    &data,
                    &raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await
            }
            "/scrobble/v1" => self.invoke_scrobble_v1(&query, &raw_cookie).await,
            other => Err(PluginError::NotFound(format!(
                "unsupported NCM gateway route: {other}"
            ))),
        }
    }

    async fn fetch_song_details_chunked(
        &self,
        ids: &[String],
        raw_cookie: &str,
    ) -> Result<NcmGatewayResponse> {
        let mut all_songs = Vec::new();
        let mut all_privileges = Vec::new();
        let mut collected_cookies = Vec::new();
        let mut last_status = 200u16;

        for chunk in ids.chunks(500) {
            let c_items: Vec<Value> = chunk
                .iter()
                .map(|id| serde_json::json!({ "id": id }))
                .collect();
            let data = serde_json::json!({ "c": serde_json::to_string(&c_items)? });
            let resp = self
                .dispatch_api(
                    "/weapi/v3/song/detail",
                    &data,
                    raw_cookie,
                    NcmCryptoMode::Weapi,
                )
                .await?;
            last_status = resp.status;
            collected_cookies.extend(resp.cookie);
            if let Some(songs) = resp.body.get("songs").and_then(Value::as_array) {
                all_songs.extend(songs.iter().cloned());
            }
            if let Some(privs) = resp.body.get("privileges").and_then(Value::as_array) {
                all_privileges.extend(privs.iter().cloned());
            }
        }

        Ok(NcmGatewayResponse {
            status: last_status,
            body: serde_json::json!({
                "code": 200,
                "songs": all_songs,
                "privileges": all_privileges,
            }),
            cookie: collected_cookies,
        })
    }

    /// Executes `scrobble/v1` using NCBL v3 paired sequential uploads (`_plv` first, then `_pld`).
    async fn invoke_scrobble_v1(
        &self,
        query: &Map<String, Value>,
        raw_cookie: &str,
    ) -> Result<NcmGatewayResponse> {
        let song_id = str_param(query, "id")?;
        let played = int_param(query, "time", 0);
        let total = int_param(query, "total", played);
        if played <= 0 || total <= 0 || song_id.parse::<u64>().unwrap_or(0) == 0 {
            return Err(PluginError::InvalidInput("无效的歌曲或听歌时长".into()));
        }
        let mut cookies = Self::parse_raw_cookie_map(raw_cookie);
        if cookies.get("MUSIC_U").is_none_or(String::is_empty) {
            return Err(PluginError::InvalidInput("请先登录网易云音乐".into()));
        }
        let user_id = str_opt(query, "uid")
            .or_else(|| cookies.get("uid").cloned())
            .unwrap_or_default();
        let device_id = match cookies.get("deviceId").or_else(|| cookies.get("sDeviceId")) {
            Some(id) if !id.is_empty() => id.clone(),
            _ => self.device_id().await,
        };
        let mut app_ver = cookies
            .get("appver")
            .cloned()
            .unwrap_or_else(|| self.config.app_ver.clone());
        if app_ver.split('.').count() == 3
            && let Some(code) = cookies.get("versioncode")
        {
            app_ver.push('.');
            app_ver.push_str(code);
        }
        cookies.insert("os".into(), "pc".into());
        cookies.insert("appver".into(), app_ver.clone());
        cookies.insert("deviceId".into(), device_id.clone());
        cookies
            .entry("channel".into())
            .or_insert_with(|| "netease".into());
        // Use the same session in both logs and the HTTP request. Never echo it in receipts.
        let mut meta = serde_json::json!({});
        for field in [
            "JSESSIONID-WYYY",
            "MUSIC_U",
            "NMTID",
            "WEVNSM",
            "WNMCID",
            "__csrf",
            "_iuqxldmzr_",
            "_ntes_nnid",
            "_ntes_nuid",
            "channel",
            "clientSign",
            "mode",
            "ntes_kaola_ad",
            "osver",
        ] {
            if let Some(value) = cookies.get(field) {
                meta[field] = Value::String(value.clone());
            }
        }
        let cookie_header = Self::format_cookie_header(&cookies);
        let source_id = str_opt(query, "sourceid")
            .filter(|id| id != "0")
            .unwrap_or_else(|| song_id.clone());
        let (plv, pld) = build_listening_logs(
            &ScrobbleNcblRequest {
                song_id,
                source_id,
                source_type: str_opt(query, "source").unwrap_or_else(|| "list".into()),
                played_seconds: played as u64,
                device_id,
                os: "pc".into(),
                app_ver,
                user_id,
                timestamp_ms: chrono::Utc::now().timestamp_millis(),
                end_action: str_opt(query, "end").unwrap_or_else(|| "interrupt".into()),
                bitrate: int_param(query, "bitrate", 320).clamp(1, u32::MAX as i64) as u32,
            },
            total as u64,
            &str_opt(query, "level").unwrap_or_else(|| "exhigh".into()),
            meta,
        )?;

        let opts = NCM_ACTIVE_REQ_OPTS
            .try_with(|o| o.clone())
            .unwrap_or_default();
        let ua = opts
            .user_agent
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_USER_AGENT);
        let plv_res = self
            .upload_ncbl_part(&plv.file_name, &plv.bytes, &cookie_header, ua)
            .await
            .map_err(|e| PluginError::Network(format!("网易云未确认播放记录 (PLV)：{e}")))?;
        let pld_res = self
            .upload_ncbl_part(&pld.file_name, &pld.bytes, &cookie_header, ua)
            .await
            .map_err(|e| {
                PluginError::Network(format!("网易云已接收播放记录，但未确认时长 (PLD)：{e}"))
            })?;

        Ok(NcmGatewayResponse {
            status: 200,
            body: serde_json::json!({
                "code": 200,
                "data": "scrobble_v1 上报成功",
                "details": {
                    "plv": {
                        "fileName": plv.file_name,
                        "response": plv_res,
                    },
                    "pld": {
                        "fileName": pld.file_name,
                        "response": pld_res,
                    },
                },
            }),
            cookie: Vec::new(),
        })
    }

    async fn upload_ncbl_part(
        &self,
        file_name: &str,
        bytes: &[u8],
        cookie_header: &str,
        user_agent: &str,
    ) -> Result<Value> {
        let boundary = format!("----TwilightNcblBoundary{}", uuid::Uuid::new_v4().simple());
        let body = build_ncbl_multipart_body(&boundary, file_name, bytes);
        let url_str = format!(
            "{}/api/clientlog/encrypt/upload?multiupload=true",
            self.config.clientlog_domain.trim_end_matches('/')
        );
        let url = Url::parse(&url_str).map_err(|e| {
            PluginError::InvalidInput(format!("invalid clientlog URL `{url_str}`: {e}"))
        })?;

        let mut headers = vec![
            (
                "Content-Type".into(),
                format!("multipart/form-data; boundary={boundary}"),
            ),
            ("User-Agent".into(), user_agent.to_string()),
            ("Referer".into(), "https://music.163.com/di".into()),
            ("Accept-Language".into(), "zh-CN,zh;q=0.8".into()),
        ];
        if !cookie_header.is_empty() {
            headers.push(("Cookie".into(), cookie_header.into()));
        }
        let resp = self
            .http
            .send_once(Method::POST, &url, &headers, Some(&body), None)
            .await?;
        if !resp.status().is_success() {
            return Err(PluginError::Network(format!(
                "HTTP {}",
                resp.status().as_u16()
            )));
        }
        let raw_bytes = read_response_bounded(resp, MAX_API_RESPONSE_BYTES).await?;
        let parsed: Value = serde_json::from_slice(&raw_bytes)
            .map_err(|_| PluginError::Network("无效的上传回执".into()))?;
        let code = parsed["code"].as_i64().unwrap_or(-1);
        if code != 200
            || !parsed["data"]["successfiles"]
                .as_array()
                .is_some_and(|files| files.iter().any(|f| f == file_name))
        {
            return Err(PluginError::Network(format!("文件未获确认 (code={code})")));
        }
        Ok(serde_json::json!({"code": code, "data": {"successfiles": [file_name]}}))
    }

    /// Low-level dispatcher constructing WEAPI, EAPI, LINUXAPI, or XEAPI encrypted HTTP requests.
    /// Automatically inherits task-scoped `NcmRequestOptions` (`noCookie`, `ua`, `crypto`) when invoked via `invoke`.
    pub async fn dispatch_api(
        &self,
        uri: &str,
        data: &Value,
        raw_cookie: &str,
        mode: NcmCryptoMode,
    ) -> Result<NcmGatewayResponse> {
        let opts = NCM_ACTIVE_REQ_OPTS
            .try_with(|o| o.clone())
            .unwrap_or_default();
        self.dispatch_api_with_options(uri, data, raw_cookie, mode, &opts)
            .await
    }

    /// Explicit options dispatcher allowing callers to specify `no_cookie`, literal `User-Agent`, and `crypto` mode.
    pub async fn dispatch_api_with_options(
        &self,
        uri: &str,
        data: &Value,
        raw_cookie: &str,
        mode: NcmCryptoMode,
        opts: &NcmRequestOptions,
    ) -> Result<NcmGatewayResponse> {
        let effective_mode = opts.explicit_crypto.unwrap_or(mode);
        let effective_uri: String =
            if effective_mode == NcmCryptoMode::Eapi && uri.starts_with("/weapi/") {
                uri.replacen("/weapi/", "/eapi/", 1)
            } else {
                uri.to_string()
            };

        let mut cookies = if opts.no_cookie {
            BTreeMap::new()
        } else {
            self.parse_with_anon_cookies(raw_cookie).await
        };
        if !opts.no_cookie {
            cookies
                .entry("os".into())
                .or_insert_with(|| self.config.os.clone());
            cookies
                .entry("appver".into())
                .or_insert_with(|| self.config.app_ver.clone());
        }
        let csrf_token = if opts.no_cookie {
            String::new()
        } else {
            cookies.get("__csrf").cloned().unwrap_or_default()
        };
        let cookie_header = if opts.no_cookie {
            String::new()
        } else {
            Self::format_cookie_header(&cookies)
        };
        let ua = opts
            .user_agent
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_USER_AGENT);

        let mut headers = vec![
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
            ("User-Agent".into(), ua.to_string()),
            ("Referer".into(), self.config.domain.clone()),
        ];
        if !cookie_header.is_empty() {
            headers.push(("Cookie".into(), cookie_header));
        }

        let uri = effective_uri.as_str();
        let (target_url, body_bytes, xeapi_dyn_key) = match effective_mode {
            NcmCryptoMode::Weapi => {
                let mut payload_obj = data.as_object().cloned().unwrap_or_default();
                payload_obj.insert("csrf_token".into(), Value::String(csrf_token.clone()));
                let json_str = serde_json::to_string(&Value::Object(payload_obj))?;
                let enc = weapi(&json_str)?;
                let url = format!(
                    "{}{}?csrf_token={}",
                    self.config.domain.trim_end_matches('/'),
                    uri,
                    urlencoding_component(&csrf_token)
                );
                let form = format!(
                    "params={}&encSecKey={}",
                    urlencoding_component(&enc.params),
                    urlencoding_component(&enc.enc_sec_key)
                );
                (url, form.into_bytes(), None)
            }
            NcmCryptoMode::Eapi => {
                let mut payload_obj = data.as_object().cloned().unwrap_or_default();
                let header_meta = serde_json::json!({
                    "os": self.config.os,
                    "appver": self.config.app_ver,
                    "deviceId": self.device_id().await,
                    "requestId": format!("{}", chrono::Utc::now().timestamp_millis()),
                    "__csrf": csrf_token,
                });
                payload_obj.insert("header".into(), header_meta);
                let json_str = serde_json::to_string(&Value::Object(payload_obj))?;
                let eapi_path = uri.replacen("/eapi/", "/api/", 1);
                let enc = eapi(&eapi_path, &json_str)?;
                let url = format!("{}{}", self.config.api_domain.trim_end_matches('/'), uri);
                let form = format!("params={}", urlencoding_component(&enc.params));
                headers.push(("x-aeapi".into(), "true".into()));
                (url, form.into_bytes(), None)
            }
            NcmCryptoMode::LinuxApi => {
                let wrapped = serde_json::json!({
                    "method": "POST",
                    "url": format!("{}{}", self.config.domain.trim_end_matches('/'), uri.replacen("/linuxapi/", "/api/", 1)),
                    "params": data,
                });
                let enc = linuxapi(&wrapped.to_string())?;
                let url = format!(
                    "{}/api/linux/forward",
                    self.config.domain.trim_end_matches('/')
                );
                let form = format!("eparams={}", urlencoding_component(&enc.eparams));
                (url, form.into_bytes(), None)
            }
            NcmCryptoMode::Xeapi => {
                let state = self.ensure_xeapi_key().await?;
                let mut dyn_key = [0u8; 16];
                rand::thread_rng().fill_bytes(&mut dyn_key);
                let json_str = serde_json::to_string(data)?;
                let payload = xeapi_encrypt_with_server_key(
                    state.server_pub_raw.as_ref().unwrap(),
                    &dyn_key,
                    &self.config.os,
                    &state.sk,
                    &state.version,
                    &state.sess_id,
                    &json_str,
                )?;
                let ts = chrono::Utc::now().timestamp_millis().to_string();
                let nonce = uuid::Uuid::new_v4().simple().to_string();
                let sig = xeapi_sign(&ts, &nonce)?;
                headers.push(("X-AEAPI-TIMESTAMP".into(), ts));
                headers.push(("X-AEAPI-NONCE".into(), nonce));
                headers.push(("X-AEAPI-SIGN".into(), sig));
                headers.push(("S".into(), payload.s_header));
                headers.push(("B".into(), payload.b_header));
                headers.push(("R".into(), payload.r_header));
                let url = format!("{}{}", self.config.xeapi_domain.trim_end_matches('/'), uri);
                let form = format!("params={}", urlencoding_component(&payload.params));
                (url, form.into_bytes(), Some(dyn_key))
            }
            NcmCryptoMode::Plain => {
                let url = format!("{}{}", self.config.api_domain.trim_end_matches('/'), uri);
                let form = data.as_object().map(|obj| {
                    obj.iter().map(|(key, value)| {
                        let value = match value {
                            Value::Bool(v) => v.to_string(),
                            Value::String(v) => v.clone(),
                            _ => value.to_string(),
                        };
                        format!("{}={}", urlencoding_component(key), urlencoding_component(&value))
                    }).collect::<Vec<_>>().join("&")
                }).unwrap_or_default();
                (url, form.into_bytes(), None)
            }
        };

        let parsed_url = Url::parse(&target_url).map_err(|e| {
            PluginError::InvalidInput(format!("invalid NCM URL `{target_url}`: {e}"))
        })?;

        let resp = self
            .http
            .send_once(Method::POST, &parsed_url, &headers, Some(&body_bytes), None)
            .await?;

        let status = resp.status().as_u16();
        let set_cookies: Vec<String> = resp
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|hv| hv.to_str().ok())
            .map(ToString::to_string)
            .collect();

        let raw_bytes = read_response_bounded(resp, MAX_API_RESPONSE_BYTES).await?;
        let decoded_bytes = match effective_mode {
            NcmCryptoMode::Eapi => {
                eapi_res_decrypt(&raw_bytes).unwrap_or_else(|_| raw_bytes.clone())
            }
            NcmCryptoMode::Xeapi => {
                if let Some(dk) = xeapi_dyn_key {
                    xeapi_decrypt_response(&raw_bytes, &dk).unwrap_or_else(|_| raw_bytes.clone())
                } else {
                    raw_bytes.clone()
                }
            }
            _ => raw_bytes.clone(),
        };

        let body: Value = serde_json::from_slice(&decoded_bytes).unwrap_or_else(|_| {
            serde_json::json!({
                "code": status,
                "raw": String::from_utf8_lossy(&decoded_bytes).to_string(),
            })
        });

        Ok(NcmGatewayResponse {
            status,
            body,
            cookie: set_cookies,
        })
    }

    async fn ensure_xeapi_key(&self) -> Result<XeapiSessionState> {
        {
            let guard = self.xeapi_state.read().await;
            if guard.server_pub_raw.is_some() {
                return Ok(guard.clone());
            }
        }
        let key_url = format!(
            "{}/api/gorilla/anti/crawler/security/key/get",
            self.config.xeapi_domain.trim_end_matches('/')
        );
        let parsed = Url::parse(&key_url)
            .map_err(|e| PluginError::InvalidInput(format!("invalid XEAPI key URL: {e}")))?;
        let ts = chrono::Utc::now().timestamp_millis().to_string();
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let sig = xeapi_sign(&ts, &nonce)?;
        let headers = vec![
            ("User-Agent".into(), DEFAULT_USER_AGENT.into()),
            ("X-AEAPI-TIMESTAMP".into(), ts),
            ("X-AEAPI-NONCE".into(), nonce),
            ("X-AEAPI-SIGN".into(), sig),
        ];
        let resp = self
            .http
            .send_once(Method::POST, &parsed, &headers, Some(b""), None)
            .await?;
        let raw = read_response_bounded(resp, 1024 * 1024).await?;
        let val: Value = serde_json::from_slice(&raw)?;
        let pk_b64 = val
            .pointer("/data/pk")
            .or_else(|| val.get("pk"))
            .and_then(Value::as_str)
            .ok_or_else(|| PluginError::Network("XEAPI key response missing `pk`".into()))?;
        let pk_bytes = B64.decode(pk_b64.trim()).map_err(|e| {
            PluginError::Security(format!("invalid XEAPI server pubkey base64: {e}"))
        })?;
        let server_pub_raw: [u8; 32] = pk_bytes.try_into().map_err(|_| {
            PluginError::Security("XEAPI server X25519 key must be 32 bytes".into())
        })?;
        let state = XeapiSessionState {
            server_pub_raw: Some(server_pub_raw),
            sk: val
                .pointer("/data/sk")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            sess_id: val
                .pointer("/data/sessId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            version: val
                .pointer("/data/version")
                .and_then(Value::as_str)
                .unwrap_or("1")
                .to_string(),
        };
        *self.xeapi_state.write().await = state.clone();
        Ok(state)
    }

    async fn parse_with_anon_cookies(&self, raw_cookie: &str) -> BTreeMap<String, String> {
        let mut map = Self::parse_raw_cookie_map(raw_cookie);
        if !map.contains_key("MUSIC_U")
            && !map.contains_key("MUSIC_A")
            && let Some(anon) = self.anonymous_cookie.read().await.as_deref()
        {
            for (k, v) in Self::parse_raw_cookie_map(anon) {
                map.entry(k).or_insert(v);
            }
        }
        map
    }
}

fn normalize_route_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('/');
    format!("/{trimmed}")
}

fn str_param(map: &Map<String, Value>, key: &str) -> Result<String> {
    str_opt(map, key)
        .ok_or_else(|| PluginError::InvalidInput(format!("NCM route missing parameter `{key}`")))
}

fn str_opt(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(|v| match v {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn int_param(map: &Map<String, Value>, key: &str, default: i64) -> i64 {
    match map.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(default),
        _ => default,
    }
}

fn bool_param(map: &Map<String, Value>, key: &str, default: bool) -> bool {
    match map.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => true,
            "false" | "0" | "no" => false,
            _ => default,
        },
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => default,
    }
}

fn value_as_id_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn urlencoding_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}
