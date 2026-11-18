//! UPnP / DLNA `ContentDirectory:1` adapter supporting device description probing,
//! SOAP `#Browse` (`BrowseDirectChildren` & `BrowseMetadata`), DIDL-Lite XML parsing,
//! direct `<res>` URL playback, and HTTP ranged streaming.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue, RANGE};
use tokio::sync::RwLock;
use url::Url;

use crate::adapters::{
    BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession, build_http_client,
    map_reqwest_error, push_xml_general_ref, push_xml_text_event, read_bounded_response_bytes,
    response_to_async_read, validate_http_url, verify_http_range_response, xml_local_name,
};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    NetworkAuth, NetworkEntry, NetworkEntryKind, NetworkEntryMetadata, NetworkProtocol,
    NetworkSourceProfile, build_network_entry_id, infer_entry_kind, infer_mime_type_from_name,
    join_remote_path, normalize_remote_path, parent_remote_path,
};

const DESCRIPTION_PROBE_PATHS: &[&str] = &[
    "/",
    "/rootDesc.xml",
    "/description.xml",
    "/upnp/description.xml",
];
const MAX_XML_BYTES: usize = 8 * 1024 * 1024;
const CONTENT_DIRECTORY_URN: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
const SOAP_ACTION_BROWSE: &str = "\"urn:schemas-upnp-org:service:ContentDirectory:1#Browse\"";

/// UPnP / DLNA MediaServer adapter.
#[derive(Debug, Default)]
pub struct DlnaAdapter;

impl NetworkSourceAdapter for DlnaAdapter {
    fn protocol(&self) -> NetworkProtocol {
        NetworkProtocol::Dlna
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        _auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let connect_ms = profile.options.connect_timeout_ms.min(30_000);
            let client = build_http_client(
                connect_ms,
                profile.options.transfer_timeout_ms,
                profile.options.allow_self_signed_tls,
                true,
            )?;

            let control_url = discover_content_directory(&client, profile).await?;
            let path_to_object_id = RwLock::new(HashMap::from([("/".to_owned(), "0".to_owned())]));
            let session = DlnaSession {
                profile_id: profile.id.clone(),
                client,
                control_url,
                path_to_object_id,
                entry_cache: RwLock::new(HashMap::new()),
            };

            let _ = session.browse("0", "BrowseDirectChildren", 0, 1).await?;
            Ok(Box::new(session) as Box<dyn NetworkSourceSession>)
        })
    }
}

struct DlnaSession {
    profile_id: String,
    client: reqwest::Client,
    control_url: Url,
    path_to_object_id: RwLock<HashMap<String, String>>,
    entry_cache: RwLock<HashMap<String, NetworkEntry>>,
}

impl NetworkSourceSession for DlnaSession {
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let object_id = self.resolve_object_id(&norm).await;
            let mut entries = Vec::new();
            let mut start_index = 0usize;
            const PAGE_SIZE: usize = 500;

            loop {
                let page = self
                    .browse(&object_id, "BrowseDirectChildren", start_index, PAGE_SIZE)
                    .await?;
                let fetched = page.items.len();
                for item in page.items {
                    let entry = self.materialize_entry(&norm, item).await?;
                    entries.push(entry);
                }
                if fetched == 0 || start_index + fetched >= page.total_matches {
                    break;
                }
                start_index += fetched;
            }
            Ok(entries)
        })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            if let Some(cached) = self.entry_cache.read().await.get(&norm).cloned() {
                return Ok(cached);
            }
            let object_id = self.resolve_object_id(&norm).await;
            let page = self.browse(&object_id, "BrowseMetadata", 0, 1).await?;
            let item = page.items.into_iter().next().ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("DLNA object '{object_id}' not found"),
                )
            })?;
            let parent = parent_remote_path(&norm);
            self.materialize_entry(&parent, item).await
        })
    }

    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            let entry = self.stat(remote_path).await?;
            let url_str = entry.playback_url.as_deref().ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!(
                        "DLNA entry '{}' has no playable <res> URL",
                        entry.remote_path
                    ),
                )
            })?;
            let url = validate_http_url(url_str, true)?;
            let mut req = self.client.get(url);
            if start_byte > 0 {
                req = req.header(RANGE, format!("bytes={start_byte}-"));
            }
            let response = req.send().await.map_err(|err| map_reqwest_error(&err))?;
            if start_byte == 0 && !response.status().is_success() {
                return Err(NetworkError::source(
                    NetworkError::code_from_http_status(response.status().as_u16()),
                    format!("DLNA stream HTTP {}", response.status()),
                ));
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
            if let Some(url) = &entry.playback_url {
                return Ok(Some(url.clone()));
            }
            let fresh = self.stat(&entry.remote_path).await?;
            Ok(fresh.playback_url)
        })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl DlnaSession {
    async fn resolve_object_id(&self, norm_path: &str) -> String {
        if norm_path == "/" {
            return "0".to_owned();
        }
        if let Some(id) = self.path_to_object_id.read().await.get(norm_path).cloned() {
            return id;
        }
        let seg = norm_path.rsplit('/').next().unwrap_or("0");
        if let Some((_, obj_id)) = seg.rsplit_once("::") {
            return obj_id.to_owned();
        }
        seg.to_owned()
    }

    async fn materialize_entry(
        &self,
        parent_dir: &str,
        item: DidlItem,
    ) -> NetworkResult<NetworkEntry> {
        let display_name = item.title.clone().unwrap_or_else(|| item.id.clone());
        let safe_name = sanitize_dlna_segment(&display_name);
        let segment = format!("{safe_name}::{}", sanitize_dlna_segment(&item.id));
        let remote_path = join_remote_path(parent_dir, &segment)?;

        self.path_to_object_id
            .write()
            .await
            .insert(remote_path.clone(), item.id.clone());

        let is_audio_class = item
            .upnp_class
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains("audioitem"));
        let mime = item.mime_type.clone().or_else(|| {
            (!item.is_container)
                .then(|| infer_mime_type_from_name(&display_name).map(ToOwned::to_owned))
                .flatten()
        });
        let kind = if item.is_container {
            NetworkEntryKind::Folder
        } else if is_audio_class {
            NetworkEntryKind::Audio
        } else {
            infer_entry_kind(false, &display_name, mime.as_deref())
        };

        let metadata = if kind == NetworkEntryKind::Audio {
            Some(NetworkEntryMetadata {
                title: item.title.clone(),
                artist: item.artist.clone(),
                artists: item.artist.clone().map(|a| vec![a]),
                album: item.album.clone(),
                duration_secs: item.duration_secs,
                ..NetworkEntryMetadata::default()
            })
        } else {
            None
        };

        let id = build_network_entry_id(NetworkProtocol::Dlna, &self.profile_id, &remote_path)?;
        let entry = NetworkEntry {
            id,
            profile_id: self.profile_id.clone(),
            protocol: NetworkProtocol::Dlna,
            remote_path: remote_path.clone(),
            parent_path: normalize_remote_path(parent_dir)?,
            name: display_name,
            kind,
            size_bytes: item.size_bytes,
            mtime_ms: None,
            mime_type: mime,
            metadata,
            playback_url: item.res_url,
        };
        self.entry_cache
            .write()
            .await
            .insert(remote_path, entry.clone());
        Ok(entry)
    }

    async fn browse(
        &self,
        object_id: &str,
        browse_flag: &str,
        starting_index: usize,
        requested_count: usize,
    ) -> NetworkResult<DidlBrowsePage> {
        let escaped_id = escape_xml_text(object_id);
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:Browse xmlns:u="{CONTENT_DIRECTORY_URN}">
      <ObjectID>{escaped_id}</ObjectID>
      <BrowseFlag>{browse_flag}</BrowseFlag>
      <Filter>*</Filter>
      <StartingIndex>{starting_index}</StartingIndex>
      <RequestedCount>{requested_count}</RequestedCount>
      <SortCriteria></SortCriteria>
    </u:Browse>
  </s:Body>
</s:Envelope>"#
        );

        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/xml; charset=\"utf-8\""),
        );
        headers.insert("SOAPACTION", HeaderValue::from_static(SOAP_ACTION_BROWSE));

        let response = self
            .client
            .post(self.control_url.clone())
            .headers(headers)
            .body(body)
            .send()
            .await
            .map_err(|err| map_reqwest_error(&err))?;

        let status = response.status();
        if !status.is_success() {
            return Err(NetworkError::source(
                NetworkError::code_from_http_status(status.as_u16()),
                format!("DLNA SOAP Browse failed with HTTP {status}"),
            ));
        }

        let bytes = read_bounded_response_bytes(response, MAX_XML_BYTES).await?;
        parse_soap_browse_response(&bytes)
    }
}

async fn discover_content_directory(
    client: &reqwest::Client,
    profile: &NetworkSourceProfile,
) -> NetworkResult<Url> {
    let candidates = build_probe_urls(profile)?;
    let mut last_err = NetworkError::source(
        NetworkSourceErrorCode::NotFound,
        "DLNA ContentDirectory service not found on probed description URLs",
    );

    for candidate in candidates {
        let resp = match client.get(candidate.clone()).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = NetworkError::source(
                    NetworkError::code_from_http_status(r.status().as_u16()),
                    format!("DLNA probe {} returned HTTP {}", candidate, r.status()),
                );
                continue;
            }
            Err(err) => {
                last_err = map_reqwest_error(&err);
                continue;
            }
        };

        let xml_bytes = match read_bounded_response_bytes(resp, MAX_XML_BYTES).await {
            Ok(b) => b,
            Err(err) => {
                last_err = err;
                continue;
            }
        };

        if let Some(control_url_str) = parse_content_directory_control_url(&xml_bytes)? {
            let resolved = candidate.join(control_url_str.trim()).map_err(|err| {
                NetworkError::Parse(format!(
                    "invalid DLNA controlURL '{control_url_str}': {err}"
                ))
            })?;
            return validate_http_url(resolved.as_str(), true);
        }
    }

    Err(last_err)
}

fn build_probe_urls(profile: &NetworkSourceProfile) -> NetworkResult<Vec<Url>> {
    let mut urls = Vec::new();
    if let Some(device_url) = profile
        .device_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let parsed = validate_http_url(device_url, true)?;
        urls.push(parsed.clone());
        let origin = format!(
            "{}://{}{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or_default(),
            parsed.port().map_or_else(String::new, |p| format!(":{p}"))
        );
        for suffix in DESCRIPTION_PROBE_PATHS {
            if let Ok(u) = validate_http_url(&format!("{origin}{suffix}"), true)
                && !urls.contains(&u)
            {
                urls.push(u);
            }
        }
        return Ok(urls);
    }

    let host = profile.host.trim();
    if host.is_empty() {
        return Err(NetworkError::source(
            NetworkSourceErrorCode::InvalidProfile,
            "DLNA profile requires deviceUrl or host",
        ));
    }
    let port_part = profile.port.map_or_else(String::new, |p| format!(":{p}"));
    for suffix in DESCRIPTION_PROBE_PATHS {
        let candidate = validate_http_url(&format!("http://{host}{port_part}{suffix}"), true)?;
        urls.push(candidate);
    }
    Ok(urls)
}

fn parse_content_directory_control_url(xml_bytes: &[u8]) -> NetworkResult<Option<String>> {
    let xml = String::from_utf8_lossy(xml_bytes);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);

    let mut in_service = false;
    let mut service_type = String::new();
    let mut control_url = String::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                if local == "service" {
                    in_service = true;
                    service_type.clear();
                    control_url.clear();
                }
                text_buf.clear();
            }
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::End(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                if in_service {
                    match local.as_str() {
                        "servicetype" => service_type = text_buf.trim().to_owned(),
                        "controlurl" => control_url = text_buf.trim().to_owned(),
                        "service" => {
                            in_service = false;
                            if service_type.contains("ContentDirectory") && !control_url.is_empty()
                            {
                                return Ok(Some(control_url));
                            }
                        }
                        _ => {}
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!(
                    "invalid DLNA device description XML: {err}"
                )));
            }
            _ => {}
        }
    }
    Ok(None)
}

#[derive(Debug, Default)]
struct DidlBrowsePage {
    items: Vec<DidlItem>,
    total_matches: usize,
}

#[derive(Debug, Default)]
struct DidlItem {
    id: String,
    is_container: bool,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    upnp_class: Option<String>,
    res_url: Option<String>,
    mime_type: Option<String>,
    size_bytes: Option<u64>,
    duration_secs: Option<f64>,
}

fn parse_soap_browse_response(soap_bytes: &[u8]) -> NetworkResult<DidlBrowsePage> {
    let xml = String::from_utf8_lossy(soap_bytes);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);

    let mut result_xml = String::new();
    let mut total_matches = 0usize;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(_)) => text_buf.clear(),
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::CData(ev)) => {
                let decoded = ev
                    .decode()
                    .map_err(|err| NetworkError::Parse(err.to_string()))?;
                text_buf.push_str(&decoded);
            }
            Ok(Event::End(ev)) => {
                match xml_local_name(ev.name().as_ref()).as_str() {
                    "result" => result_xml = text_buf.trim().to_owned(),
                    "totalmatches" => {
                        total_matches = text_buf.trim().parse().unwrap_or(0);
                    }
                    _ => {}
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!(
                    "invalid DLNA SOAP response XML: {err}"
                )));
            }
            _ => {}
        }
    }

    let items = if result_xml.is_empty() {
        Vec::new()
    } else {
        parse_didl_lite(&result_xml)?
    };
    if total_matches == 0 {
        total_matches = items.len();
    }
    Ok(DidlBrowsePage {
        items,
        total_matches,
    })
}

fn parse_didl_lite(didl_xml: &str) -> NetworkResult<Vec<DidlItem>> {
    let mut reader = Reader::from_str(didl_xml);
    reader.config_mut().trim_text(false);

    let mut out = Vec::new();
    let mut current: Option<DidlItem> = None;
    let mut current_res_mime: Option<String> = None;
    let mut current_res_size: Option<u64> = None;
    let mut current_res_duration: Option<f64> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                if local == "container" || local == "item" {
                    let mut item = DidlItem {
                        is_container: local == "container",
                        ..DidlItem::default()
                    };
                    for attr in ev.attributes().flatten() {
                        if xml_local_name(attr.key.as_ref()) == "id"
                            && let Ok(raw) = std::str::from_utf8(attr.value.as_ref())
                            && let Ok(val) = quick_xml::escape::unescape(raw)
                        {
                            item.id = val.into_owned();
                        }
                    }
                    current = Some(item);
                } else if local == "res" {
                    current_res_mime = None;
                    current_res_size = None;
                    current_res_duration = None;
                    for attr in ev.attributes().flatten() {
                        let name = xml_local_name(attr.key.as_ref());
                        let Ok(raw) = std::str::from_utf8(attr.value.as_ref()) else {
                            continue;
                        };
                        let Ok(val) = quick_xml::escape::unescape(raw) else {
                            continue;
                        };
                        match name.as_str() {
                            "size" => current_res_size = val.parse::<u64>().ok(),
                            "duration" => current_res_duration = parse_dlna_duration(&val),
                            "protocolinfo" => {
                                let parts: Vec<&str> = val.split(':').collect();
                                if parts.len() >= 3 && !parts[2].is_empty() && parts[2] != "*" {
                                    current_res_mime = Some(parts[2].to_owned());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::End(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                let val = text_buf.trim();
                if let Some(item) = current.as_mut() {
                    match local.as_str() {
                        "title" if !val.is_empty() => item.title = Some(val.to_owned()),
                        "artist" | "creator" if item.artist.is_none() && !val.is_empty() => {
                            item.artist = Some(val.to_owned());
                        }
                        "album" if !val.is_empty() => item.album = Some(val.to_owned()),
                        "class" if !val.is_empty() => item.upnp_class = Some(val.to_owned()),
                        "res" if item.res_url.is_none() && !val.is_empty() => {
                            item.res_url = Some(val.to_owned());
                            item.mime_type = current_res_mime.take();
                            item.size_bytes = current_res_size.take();
                            item.duration_secs = current_res_duration.take();
                        }
                        "container" | "item" => {
                            if let Some(done) = current.take()
                                && !done.id.is_empty()
                            {
                                out.push(done);
                            }
                        }
                        _ => {}
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!(
                    "invalid DLNA DIDL-Lite XML: {err}"
                )));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn parse_dlna_duration(raw: &str) -> Option<f64> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    match parts.as_slice() {
        [h, m, s] => {
            let hours: f64 = h.parse().ok()?;
            let mins: f64 = m.parse().ok()?;
            let secs: f64 = s.parse().ok()?;
            Some(hours * 3600.0 + mins * 60.0 + secs)
        }
        [m, s] => {
            let mins: f64 = m.parse().ok()?;
            let secs: f64 = s.parse().ok()?;
            Some(mins * 60.0 + secs)
        }
        _ => raw.trim().parse().ok(),
    }
}

fn sanitize_dlna_segment(raw: &str) -> String {
    raw.replace(['/', '\\', '\0'], "_")
}

fn escape_xml_text(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
