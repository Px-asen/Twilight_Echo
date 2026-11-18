//! HTTP/HTTPS WebDAV adapter implementing manual redirect loops with credential
//! stripping, Basic auth, Digest 401 detection, PROPFIND Depth 0/1 parsing, and
//! strict HTTP `Range` / `206 Content-Range` verification.

use std::sync::LazyLock;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::DateTime;
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use reqwest::Method;
use reqwest::header::{
    AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, RANGE, WWW_AUTHENTICATE,
};
use url::Url;

use crate::adapters::{
    BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession, build_http_client,
    map_reqwest_error, percent_decode_path, push_xml_general_ref, push_xml_text_event,
    read_bounded_response_bytes, response_to_async_read, validate_http_url,
    verify_http_range_response, xml_local_name,
};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    NetworkAuth, NetworkEntry, NetworkProtocol, NetworkSourceProfile, WebdavScheme,
    build_network_entry_id, infer_entry_kind, infer_mime_type_from_name, normalize_remote_path,
    parent_remote_path,
};

const MAX_REDIRECTS: usize = 5;
const MAX_PROPFIND_BYTES: usize = 8 * 1024 * 1024;
const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:">
  <D:prop>
    <D:displayname/>
    <D:getcontentlength/>
    <D:getcontenttype/>
    <D:getlastmodified/>
    <D:resourcetype/>
  </D:prop>
</D:propfind>"#;

static DIGEST_CHALLENGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|,\s*)Digest\s+(?:realm|nonce|algorithm|qop)\s*=")
        .expect("digest challenge regex compiles")
});

/// WebDAV source adapter.
#[derive(Debug, Default)]
pub struct WebdavAdapter;

impl NetworkSourceAdapter for WebdavAdapter {
    fn protocol(&self) -> NetworkProtocol {
        NetworkProtocol::Webdav
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let origin = build_webdav_origin(profile)?;
            let auth_header = build_basic_auth_header(auth)?;
            let client = build_http_client(
                profile.options.connect_timeout_ms,
                profile.options.transfer_timeout_ms,
                profile.options.allow_self_signed_tls,
                false,
            )?;

            let session = WebdavSession {
                profile_id: profile.id.clone(),
                origin,
                client,
                auth_header,
                is_anonymous: matches!(auth, NetworkAuth::Anonymous),
            };

            let probe_path = normalize_remote_path(&profile.base_path)?;
            session.propfind(&probe_path, 0).await?;
            Ok(Box::new(session) as Box<dyn NetworkSourceSession>)
        })
    }
}

struct WebdavSession {
    profile_id: String,
    origin: Url,
    client: reqwest::Client,
    auth_header: Option<HeaderValue>,
    is_anonymous: bool,
}

impl NetworkSourceSession for WebdavSession {
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let responses = self.propfind(&norm, 1).await?;
            let mut entries = Vec::new();
            for item in responses {
                if item.remote_path == norm {
                    continue;
                }
                entries.push(self.into_network_entry(item)?);
            }
            Ok(entries)
        })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let responses = self.propfind(&norm, 0).await?;
            let matched = responses
                .into_iter()
                .find(|r| r.remote_path == norm)
                .ok_or_else(|| {
                    NetworkError::source(
                        NetworkSourceErrorCode::NotFound,
                        format!("WebDAV path '{norm}' not found in PROPFIND response"),
                    )
                })?;
            self.into_network_entry(matched)
        })
    }

    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let url = self.build_entry_url(&norm)?;
            let mut headers = HeaderMap::new();
            if start_byte > 0 {
                let range_val = format!("bytes={start_byte}-");
                headers.insert(
                    RANGE,
                    HeaderValue::from_str(&range_val)
                        .map_err(|e| NetworkError::InvalidInput(e.to_string()))?,
                );
            }
            let response = self
                .send_with_redirects(Method::GET, url, headers, None)
                .await?;
            let status = response.status();
            if start_byte == 0 && !status.is_success() {
                return Err(self.map_http_status_error(status.as_u16(), response.headers()));
            }
            verify_http_range_response(&response, start_byte)?;
            Ok(response_to_async_read(response))
        })
    }

    fn resolve_playback_url<'a>(
        &'a self,
        entry: &'a NetworkEntry,
    ) -> BoxFuture<'a, NetworkResult<Option<String>>> {
        Box::pin(async move {
            if !self.is_anonymous {
                return Ok(None);
            }
            let norm = normalize_remote_path(&entry.remote_path)?;
            Ok(Some(self.build_entry_url(&norm)?.to_string()))
        })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl WebdavSession {
    fn build_entry_url(&self, normalized_path: &str) -> NetworkResult<Url> {
        let mut url = self.origin.clone();
        {
            let mut segments = url.path_segments_mut().map_err(|()| {
                NetworkError::InvalidInput("WebDAV base URL cannot be a base".to_owned())
            })?;
            segments.clear();
            for part in normalized_path.trim_start_matches('/').split('/') {
                if !part.is_empty() {
                    segments.push(part);
                }
            }
        }
        Ok(url)
    }

    async fn propfind(&self, normalized_path: &str, depth: u8) -> NetworkResult<Vec<DavItem>> {
        let mut url = self.build_entry_url(normalized_path)?;
        if depth == 1 && !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        let method = Method::from_bytes(b"PROPFIND")
            .map_err(|e| NetworkError::InvalidInput(e.to_string()))?;
        let mut headers = HeaderMap::new();
        headers.insert(
            "Depth",
            HeaderValue::from_static(if depth == 0 { "0" } else { "1" }),
        );
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/xml; charset=utf-8"),
        );

        let response = self
            .send_with_redirects(method, url, headers, Some(PROPFIND_BODY.as_bytes()))
            .await?;

        let status = response.status();
        if !status.is_success() && status.as_u16() != 207 {
            return Err(self.map_http_status_error(status.as_u16(), response.headers()));
        }
        let bytes = read_bounded_response_bytes(response, MAX_PROPFIND_BYTES).await?;
        parse_propfind_xml(&bytes)
    }

    async fn send_with_redirects(
        &self,
        initial_method: Method,
        mut current_url: Url,
        base_headers: HeaderMap,
        body: Option<&[u8]>,
    ) -> NetworkResult<reqwest::Response> {
        let initial_host = current_url.host_str().map(ToOwned::to_owned);
        let initial_port = current_url.port_or_known_default();
        let initial_scheme = current_url.scheme().to_owned();
        let mut send_auth = true;
        let mut method = initial_method;
        let mut send_body = body;

        for hop in 0..=MAX_REDIRECTS {
            let mut req = self.client.request(method.clone(), current_url.clone());
            req = req.headers(base_headers.clone());
            if send_auth && let Some(auth_val) = &self.auth_header {
                req = req.header(AUTHORIZATION, auth_val.clone());
            }
            if let Some(payload) = send_body {
                req = req.body(payload.to_vec());
            }

            let response = req.send().await.map_err(|err| map_reqwest_error(&err))?;
            let code = response.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                if hop == MAX_REDIRECTS {
                    return Err(NetworkError::source(
                        NetworkSourceErrorCode::Network,
                        format!("WebDAV exceeded maximum redirects ({MAX_REDIRECTS})"),
                    ));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        NetworkError::source(
                            NetworkSourceErrorCode::Network,
                            format!("HTTP {code} redirect missing Location header"),
                        )
                    })?;
                let next_url = current_url.join(location).map_err(|err| {
                    NetworkError::InvalidInput(format!(
                        "invalid redirect Location '{location}': {err}"
                    ))
                })?;
                let target_url = validate_http_url(next_url.as_str(), true)?;
                let same_host = target_url.host_str() == initial_host.as_deref()
                    && target_url.port_or_known_default() == initial_port;
                let downgraded_tls = initial_scheme == "https" && target_url.scheme() == "http";
                if !same_host || downgraded_tls {
                    send_auth = false;
                }
                if matches!(code, 301..=303) && method == Method::POST {
                    method = Method::GET;
                    send_body = None;
                }
                current_url = target_url;
                continue;
            }
            return Ok(response);
        }

        unreachable!("redirect loop returns or errors within MAX_REDIRECTS")
    }

    fn map_http_status_error(&self, status: u16, headers: &HeaderMap) -> NetworkError {
        if status == 401
            && let Some(www_auth) = headers.get(WWW_AUTHENTICATE).and_then(|v| v.to_str().ok())
            && DIGEST_CHALLENGE_RE.is_match(www_auth)
        {
            return NetworkError::source(
                NetworkSourceErrorCode::Auth,
                "WebDAV server requires HTTP Digest authentication, which is not supported (use Basic Auth over HTTPS)",
            );
        }
        let code = NetworkError::code_from_http_status(status);
        NetworkError::source(code, format!("WebDAV server returned HTTP {status}"))
    }

    fn into_network_entry(&self, item: DavItem) -> NetworkResult<NetworkEntry> {
        let name = item
            .display_name
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                item.remote_path
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("root")
                    .to_owned()
            });
        let mime = item.content_type.clone().or_else(|| {
            (!item.is_collection)
                .then(|| infer_mime_type_from_name(&name).map(ToOwned::to_owned))
                .flatten()
        });
        let kind = infer_entry_kind(item.is_collection, &name, mime.as_deref());
        let id =
            build_network_entry_id(NetworkProtocol::Webdav, &self.profile_id, &item.remote_path)?;
        let parent_path = parent_remote_path(&item.remote_path);

        Ok(NetworkEntry {
            id,
            profile_id: self.profile_id.clone(),
            protocol: NetworkProtocol::Webdav,
            remote_path: item.remote_path,
            parent_path,
            name,
            kind,
            size_bytes: if item.is_collection {
                None
            } else {
                item.content_length
            },
            mtime_ms: item.mtime_ms,
            mime_type: mime,
            metadata: None,
            playback_url: None,
        })
    }
}

fn build_webdav_origin(profile: &NetworkSourceProfile) -> NetworkResult<Url> {
    let host = profile.host.trim();
    if host.is_empty() {
        return Err(NetworkError::source(
            NetworkSourceErrorCode::InvalidProfile,
            "WebDAV profile requires host",
        ));
    }
    let scheme = match profile.webdav_scheme {
        Some(WebdavScheme::Https) => "https",
        Some(WebdavScheme::Http) => "http",
        None if profile.port == Some(443) => "https",
        None => "http",
    };
    let host_formatted = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let raw = match profile.port {
        Some(port) => format!("{scheme}://{host_formatted}:{port}"),
        None => format!("{scheme}://{host_formatted}"),
    };
    validate_http_url(&raw, true)
}

fn build_basic_auth_header(auth: &NetworkAuth) -> NetworkResult<Option<HeaderValue>> {
    match auth {
        NetworkAuth::Anonymous => Ok(None),
        NetworkAuth::Password { username, password } => {
            let encoded = BASE64.encode(format!("{username}:{password}"));
            let val = HeaderValue::from_str(&format!("Basic {encoded}"))
                .map_err(|e| NetworkError::InvalidInput(e.to_string()))?;
            Ok(Some(val))
        }
        NetworkAuth::PrivateKey { .. } => Err(NetworkError::source(
            NetworkSourceErrorCode::InvalidProfile,
            "WebDAV does not support SSH privateKey credentials",
        )),
    }
}

#[derive(Debug, Default)]
struct DavItem {
    remote_path: String,
    display_name: Option<String>,
    content_length: Option<u64>,
    content_type: Option<String>,
    mtime_ms: Option<i64>,
    is_collection: bool,
}

fn parse_propfind_xml(xml_bytes: &[u8]) -> NetworkResult<Vec<DavItem>> {
    let xml = String::from_utf8_lossy(xml_bytes);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);

    let mut items = Vec::new();
    let mut current: Option<DavItem> = None;
    let mut in_propstat = false;
    let mut current_status_ok = true;
    let mut in_resourcetype = false;
    let mut tag_stack: Vec<String> = Vec::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                if local == "response" {
                    current = Some(DavItem::default());
                    current_status_ok = true;
                } else if local == "propstat" {
                    in_propstat = true;
                    current_status_ok = true;
                } else if local == "resourcetype" {
                    in_resourcetype = true;
                } else if local == "collection"
                    && in_resourcetype
                    && let Some(item) = current.as_mut()
                {
                    item.is_collection = true;
                }
                tag_stack.push(local);
                text_buf.clear();
            }
            Ok(Event::Empty(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                if local == "collection"
                    && in_resourcetype
                    && let Some(item) = current.as_mut()
                {
                    item.is_collection = true;
                }
            }
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::CData(ev)) => {
                let decoded = ev
                    .decode()
                    .map_err(|err| NetworkError::Parse(err.to_string()))?;
                text_buf.push_str(&decoded);
            }
            Ok(Event::End(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                let trimmed = text_buf.trim();
                if let Some(item) = current.as_mut() {
                    match local.as_str() {
                        "href" => {
                            if let Ok(norm) = decode_href_to_remote_path(trimmed) {
                                item.remote_path = norm;
                            }
                        }
                        "status" if in_propstat => {
                            current_status_ok =
                                !trimmed.contains(" 404 ") && !trimmed.contains(" 403 ");
                        }
                        "displayname" if current_status_ok && !trimmed.is_empty() => {
                            item.display_name = Some(trimmed.to_owned());
                        }
                        "getcontentlength" if current_status_ok => {
                            if let Ok(len) = trimmed.parse::<u64>() {
                                item.content_length = Some(len);
                            }
                        }
                        "getcontenttype" if current_status_ok && !trimmed.is_empty() => {
                            let clean = trimmed.split(';').next().unwrap_or(trimmed).trim();
                            if !clean.is_empty() {
                                item.content_type = Some(clean.to_owned());
                            }
                        }
                        "getlastmodified" if current_status_ok && !trimmed.is_empty() => {
                            if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
                                item.mtime_ms = Some(dt.timestamp_millis());
                            }
                        }
                        _ => {}
                    }
                }

                if local == "resourcetype" {
                    in_resourcetype = false;
                } else if local == "propstat" {
                    in_propstat = false;
                } else if local == "response"
                    && let Some(item) = current.take()
                    && !item.remote_path.is_empty()
                {
                    items.push(item);
                }

                tag_stack.pop();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!(
                    "invalid WebDAV PROPFIND XML: {err}"
                )));
            }
            _ => {}
        }
    }

    Ok(items)
}

fn decode_href_to_remote_path(href: &str) -> NetworkResult<String> {
    let raw_path = if href.starts_with("http://") || href.starts_with("https://") {
        Url::parse(href)
            .map(|u| u.path().to_owned())
            .map_err(|e| NetworkError::Parse(e.to_string()))?
    } else {
        href.split('?').next().unwrap_or(href).to_owned()
    };
    let decoded = percent_decode_path(&raw_path);
    normalize_remote_path(&decoded)
}
