//! DLNA / UPnP SSDP discovery & SOAP control, CUE WAV segment prep,
//! mDNS multicast discovery (`_googlecast._tcp.local` & `_twilight-core._tcp.local`),
//! and Chromecast Cast v2 TLS+Protobuf session controller.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use quick_xml::Reader;
use quick_xml::events::Event;
use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tae::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_rustls::TlsConnector;
use url::Url;

use crate::error::{BridgeError, BridgeResult};
use crate::tls::insecure_lan_client_config;

/// SSDP IPv4 multicast address and port (`239.255.255.250:1900`).
pub const SSDP_MULTICAST_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)), 1900);
/// mDNS IPv4 multicast address and port (`224.0.0.251:5353`).
pub const MDNS_MULTICAST_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), 5353);
/// Default Chromecast Cast v2 TLS port.
pub const CAST_DEFAULT_PORT: u16 = 8009;
/// Google Default Media Receiver App ID.
pub const CAST_DEFAULT_RECEIVER_APP_ID: &str = "CC1AD845";
/// Default Chromecast discovery window (2.5 seconds).
pub const CAST_DISCOVERY_WINDOW_MS: u64 = 2_500;
/// DLNA SOAP HTTP client timeout (8 seconds).
pub const DLNA_SOAP_TIMEOUT_SECS: u64 = 8;
/// Cast v2 heartbeat PING cadence (5 seconds).
pub const CAST_HEARTBEAT_INTERVAL_SECS: u64 = 5;

const UPNP_AV_TRANSPORT_SERVICE: &str = "urn:schemas-upnp-org:service:AVTransport:1";
const UPNP_RENDERING_CONTROL_SERVICE: &str = "urn:schemas-upnp-org:service:RenderingControl:1";
const CAST_NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const CAST_NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const CAST_NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const CAST_NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";

/// Cast backend discriminant matching `shared/remoteControl.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CastProtocol {
    Dlna,
    Chromecast,
}

/// Discovered DLNA renderer or Chromecast Cast v2 target (`DlnaDeviceInfo`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastDeviceInfo {
    pub usn: String,
    pub friendly_name: String,
    pub location: String,
    pub manufacturer: String,
    pub model_name: String,
    pub av_transport_url: Option<String>,
    pub rendering_control_url: Option<String>,
    pub last_seen_at_ms: u64,
    pub protocol: CastProtocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// Raw SSDP response header fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsdpResponse {
    pub location: String,
    pub usn: String,
    pub st: String,
    pub server: String,
}

/// Builds an SSDP `M-SEARCH` multicast request datagram.
#[must_use]
pub fn build_ssdp_msearch(search_target: &str, mx_seconds: u8) -> Vec<u8> {
    format!(
        "M-SEARCH * HTTP/1.1\r\n\
         HOST: 239.255.255.250:1900\r\n\
         MAN: \"ssdp:discover\"\r\n\
         MX: {mx_seconds}\r\n\
         ST: {search_target}\r\n\r\n"
    )
    .into_bytes()
}

/// Parses an SSDP HTTP/1.1 multicast response or NOTIFY message.
#[must_use]
pub fn parse_ssdp_response(raw: &str) -> Option<SsdpResponse> {
    let mut lines = raw.lines();
    let status = lines.next()?.trim();
    if !status.contains("200") && !status.starts_with("NOTIFY") {
        return None;
    }
    let mut location = None;
    let mut usn = String::new();
    let mut st = String::new();
    let mut server = String::new();
    for line in lines {
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let key = name.trim().to_ascii_lowercase();
        let value = val.trim().to_string();
        match key.as_str() {
            "location" => location = Some(value),
            "usn" => usn = value,
            "st" | "nt" => st = value,
            "server" => server = value,
            _ => {}
        }
    }
    let location = location?;
    if !location.starts_with("http://") && !location.starts_with("https://") {
        return None;
    }
    let usn = if usn.is_empty() {
        location.clone()
    } else {
        usn
    };
    Some(SsdpResponse {
        location,
        usn,
        st,
        server,
    })
}

/// Extracted UPnP MediaRenderer description fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpnpDeviceDescription {
    pub friendly_name: String,
    pub manufacturer: String,
    pub model_name: String,
    pub av_transport_url: Option<String>,
    pub rendering_control_url: Option<String>,
}

/// Parses an SSDP XML description document using `quick-xml` and resolves relative `controlURL`s.
pub fn parse_upnp_device_description(
    xml: &str,
    location_url: &str,
) -> BridgeResult<UpnpDeviceDescription> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut path_stack: Vec<String> = Vec::new();
    let mut url_base = String::new();
    let mut friendly_name = String::new();
    let mut manufacturer = String::new();
    let mut model_name = String::new();

    let mut in_service = false;
    let mut cur_service_type = String::new();
    let mut cur_control_url = String::new();
    let mut av_transport_control = None;
    let mut rendering_control = None;

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = local_xml_name(e.name().as_ref());
                if local == "service" {
                    in_service = true;
                    cur_service_type.clear();
                    cur_control_url.clear();
                }
                path_stack.push(local);
            }
            Ok(Event::End(e)) => {
                let local = local_xml_name(e.name().as_ref());
                if local == "service" && in_service {
                    if cur_service_type.contains("AVTransport:1") && av_transport_control.is_none()
                    {
                        av_transport_control = Some(cur_control_url.clone());
                    } else if cur_service_type.contains("RenderingControl:1")
                        && rendering_control.is_none()
                    {
                        rendering_control = Some(cur_control_url.clone());
                    }
                    in_service = false;
                }
                path_stack.pop();
            }
            Ok(Event::Text(t)) => {
                let text = t
                    .decode()
                    .map_err(|e| BridgeError::Protocol(format!("XML text decode error: {e}")))?
                    .trim()
                    .to_string();
                if text.is_empty() {
                    buf.clear();
                    continue;
                }
                if let Some(tag) = path_stack.last() {
                    if in_service {
                        if tag == "serviceType" {
                            cur_service_type = text;
                        } else if tag == "controlURL" {
                            cur_control_url = text;
                        }
                    } else {
                        match tag.as_str() {
                            "URLBase" if url_base.is_empty() => url_base = text,
                            "friendlyName" if friendly_name.is_empty() => friendly_name = text,
                            "manufacturer" if manufacturer.is_empty() => manufacturer = text,
                            "modelName" if model_name.is_empty() => model_name = text,
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(BridgeError::Protocol(format!("invalid UPnP XML: {e}")));
            }
            _ => {}
        }
        buf.clear();
    }

    let base_url_str = if url_base.is_empty() {
        location_url
    } else {
        url_base.as_str()
    };
    let base = Url::parse(base_url_str)
        .map_err(|e| BridgeError::Protocol(format!("invalid UPnP base URL: {e}")))?;

    Ok(UpnpDeviceDescription {
        friendly_name: if friendly_name.is_empty() {
            "DLNA Renderer".into()
        } else {
            friendly_name
        },
        manufacturer,
        model_name,
        av_transport_url: av_transport_control
            .as_deref()
            .and_then(|rel| base.join(rel).ok().map(String::from)),
        rendering_control_url: rendering_control
            .as_deref()
            .and_then(|rel| base.join(rel).ok().map(String::from)),
    })
}

fn local_xml_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    match s.rsplit_once(':') {
        Some((_, local)) => local.to_string(),
        None => s.into_owned(),
    }
}

/// Escapes special XML characters matching `shared/soap.ts`.
#[must_use]
pub fn escape_xml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Formats seconds as UPnP duration/position `H:MM:SS[.frac]`.
#[must_use]
pub fn format_upnp_time(seconds: f64) -> String {
    let clamped = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    let micros = (clamped * 1_000_000.0).round() as u64;
    let total = micros / 1_000_000;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    let frac_num = micros % 1_000_000;
    if frac_num == 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        let frac = format!("{frac_num:06}");
        let trimmed = frac.trim_end_matches('0');
        format!("{h}:{m:02}:{s:02}.{trimmed}")
    }
}

/// Parses UPnP `H:MM:SS[.frac]` duration/position string into seconds.
#[must_use]
pub fn parse_upnp_time(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let (hms, frac) = match trimmed.split_once('.') {
        Some((l, r)) => (l, Some(r)),
        None => (trimmed, None),
    };
    let mut parts = hms.split(':');
    let h: u64 = parts.next()?.parse().ok()?;
    let m: u64 = parts.next()?.parse().ok()?;
    let s: u64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || m >= 60 || s >= 60 {
        return None;
    }
    let sub = if let Some(f) = frac {
        format!("0.{f}").parse::<f64>().ok()?
    } else {
        0.0
    };
    Some((h * 3600 + m * 60 + s) as f64 + sub)
}

/// Constructs `DIDL-Lite` XML metadata payload for `SetAVTransportURI`.
#[must_use]
pub fn build_didl_lite_metadata(
    title: &str,
    artist: Option<&str>,
    album: Option<&str>,
    res_url: &str,
    content_type: Option<&str>,
) -> String {
    let title = escape_xml(if title.is_empty() { "Unknown" } else { title });
    let artist_xml = artist
        .filter(|a| !a.is_empty())
        .map(|a| format!("<upnp:artist>{}</upnp:artist>", escape_xml(a)))
        .unwrap_or_default();
    let album_xml = album
        .filter(|a| !a.is_empty())
        .map(|a| format!("<upnp:album>{}</upnp:album>", escape_xml(a)))
        .unwrap_or_default();
    let proto = content_type.filter(|c| !c.is_empty()).map_or_else(
        || "http-get:*:audio/*:*".to_string(),
        |c| format!("http-get:*:{c}:*"),
    );
    let res_url = escape_xml(res_url);
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
         <item id=\"0\" parentID=\"0\" restricted=\"1\">\
         <dc:title>{title}</dc:title>{artist_xml}{album_xml}\
         <upnp:class>object.item.audioItem.musicTrack</upnp:class>\
         <res protocolInfo=\"{proto}\">{res_url}</res>\
         </item></DIDL-Lite>"
    )
}

/// Built SOAP 1.1 action header and XML envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoapEnvelope {
    pub service_type: String,
    pub soap_action: String,
    pub body: String,
}

/// Builds a generic SOAP 1.1 envelope.
#[must_use]
pub fn build_soap_envelope(
    service_type: &str,
    action: &str,
    args: &[(&str, &str)],
) -> SoapEnvelope {
    let mut arg_xml = String::new();
    for (k, v) in args {
        arg_xml.push('<');
        arg_xml.push_str(k);
        arg_xml.push('>');
        arg_xml.push_str(&escape_xml(v));
        arg_xml.push_str("</");
        arg_xml.push_str(k);
        arg_xml.push('>');
    }
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <s:Body><u:{action} xmlns:u=\"{service_type}\">{arg_xml}</u:{action}></s:Body></s:Envelope>"
    );
    SoapEnvelope {
        service_type: service_type.to_string(),
        soap_action: format!("\"{service_type}#{action}\""),
        body,
    }
}

/// Builds an `AVTransport:1` SOAP request (`InstanceID=0`).
#[must_use]
pub fn build_av_transport_soap(action: &str, extra_args: &[(&str, &str)]) -> SoapEnvelope {
    let mut args = Vec::with_capacity(1 + extra_args.len());
    args.push(("InstanceID", "0"));
    args.extend_from_slice(extra_args);
    build_soap_envelope(UPNP_AV_TRANSPORT_SERVICE, action, &args)
}

/// Builds a `RenderingControl:1` SOAP request (`InstanceID=0`, `Channel=Master`).
#[must_use]
pub fn build_rendering_control_soap(action: &str, extra_args: &[(&str, &str)]) -> SoapEnvelope {
    let mut args = Vec::with_capacity(2 + extra_args.len());
    args.push(("InstanceID", "0"));
    args.push(("Channel", "Master"));
    args.extend_from_slice(extra_args);
    build_soap_envelope(UPNP_RENDERING_CONTROL_SERVICE, action, &args)
}

/// DLNA transport playback progress returned by polling `GetTransportInfo` + `GetPositionInfo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlnaPlaybackState {
    pub state: String,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub ended: bool,
}

/// Extracts a named XML leaf tag text inside a SOAP response using `quick-xml`.
#[must_use]
pub fn extract_xml_tag(xml: &str, tag_name: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_target = false;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                in_target = local_xml_name(e.name().as_ref()) == tag_name;
            }
            Ok(Event::End(e)) => {
                if local_xml_name(e.name().as_ref()) == tag_name {
                    in_target = false;
                }
            }
            Ok(Event::Text(t)) if in_target => {
                if let Ok(text) = t.decode() {
                    return Some(text.trim().to_string());
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

/// Async DLNA / UPnP SOAP 1.1 client with 8-second HTTP request timeout.
#[derive(Debug, Clone)]
pub struct DlnaClient {
    http: reqwest::Client,
}

impl Default for DlnaClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DlnaClient {
    /// Builds a DLNA SOAP client configured with the canonical 8s timeout.
    #[must_use]
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(DLNA_SOAP_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http }
    }

    /// Sends SSDP `M-SEARCH` multicast probes and inspects discovered UPnP MediaRenderers.
    pub async fn discover_devices(&self, window: Duration) -> BridgeResult<Vec<CastDeviceInfo>> {
        let targets = [
            "urn:schemas-upnp-org:device:MediaRenderer:1",
            "urn:schemas-upnp-org:service:AVTransport:1",
        ];
        let mut raw_hits: Vec<SsdpResponse> = Vec::new();
        tokio::task::spawn_blocking(move || -> BridgeResult<Vec<SsdpResponse>> {
            let sock = UdpSocket::bind("0.0.0.0:0")?;
            sock.set_read_timeout(Some(Duration::from_millis(250)))?;
            for target in targets {
                let pkt = build_ssdp_msearch(target, 2);
                let _ = sock.send_to(&pkt, SSDP_MULTICAST_ADDR);
            }
            let deadline = std::time::Instant::now() + window;
            let mut buf = [0u8; 4096];
            let mut hits = Vec::new();
            while std::time::Instant::now() < deadline {
                match sock.recv_from(&mut buf) {
                    Ok((len, _addr)) => {
                        let txt = String::from_utf8_lossy(&buf[..len]);
                        if let Some(parsed) = parse_ssdp_response(&txt) {
                            hits.push(parsed);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => break,
                }
            }
            Ok(hits)
        })
        .await
        .map_err(|e| BridgeError::Protocol(format!("ssdp join error: {e}")))?
        .map(|hits| {
            raw_hits = hits;
        })?;

        let mut dedup: HashMap<String, SsdpResponse> = HashMap::new();
        for hit in raw_hits {
            dedup.entry(hit.location.clone()).or_insert(hit);
        }
        let mut devices = Vec::new();
        for hit in dedup.into_values() {
            if let Ok(dev) = self.fetch_device_description(&hit.location, &hit.usn).await {
                devices.push(dev);
            }
        }
        Ok(devices)
    }

    /// Fetches and parses a UPnP device XML description document into [`CastDeviceInfo`].
    pub async fn fetch_device_description(
        &self,
        location_url: &str,
        usn: &str,
    ) -> BridgeResult<CastDeviceInfo> {
        let resp = self.http.get(location_url).send().await?;
        let status = resp.status();
        let xml = resp.text().await?;
        if !status.is_success() {
            return Err(BridgeError::Protocol(format!(
                "UPnP device description HTTP {status}"
            )));
        }
        let desc = parse_upnp_device_description(&xml, location_url)?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        Ok(CastDeviceInfo {
            usn: usn.to_string(),
            friendly_name: desc.friendly_name,
            location: location_url.to_string(),
            manufacturer: desc.manufacturer,
            model_name: desc.model_name,
            av_transport_url: desc.av_transport_url,
            rendering_control_url: desc.rendering_control_url,
            last_seen_at_ms: now_ms,
            protocol: CastProtocol::Dlna,
            host: None,
            port: None,
        })
    }

    /// Posts a built SOAP 1.1 envelope and returns the XML response body.
    pub async fn post_soap(&self, control_url: &str, soap: &SoapEnvelope) -> BridgeResult<String> {
        let resp = self
            .http
            .post(control_url)
            .header("content-type", "text/xml; charset=\"utf-8\"")
            .header("soapaction", &soap.soap_action)
            .body(soap.body.clone())
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(BridgeError::Protocol(format!(
                "DLNA SOAP HTTP {status}: {}",
                body.chars().take(240).collect::<String>()
            )));
        }
        Ok(body)
    }

    /// Invokes `AVTransport:1#SetAVTransportURI` followed immediately by `Play`.
    pub async fn load_and_play(
        &self,
        device: &CastDeviceInfo,
        media_url: &str,
        title: &str,
        artist: Option<&str>,
        album: Option<&str>,
        content_type: Option<&str>,
    ) -> BridgeResult<()> {
        self.set_media(device,media_url,title,artist,album,content_type).await?;
        self.play(device).await
    }
    pub async fn set_media(
        &self,
        device: &CastDeviceInfo,
        media_url: &str,
        title: &str,
        artist: Option<&str>,
        album: Option<&str>,
        content_type: Option<&str>,
    ) -> BridgeResult<()> {
        let ctrl = device.av_transport_url.as_deref().ok_or_else(|| {
            BridgeError::InvalidArgument("DLNA device missing AVTransport".into())
        })?;
        let didl = build_didl_lite_metadata(title, artist, album, media_url, content_type);
        let set_uri = build_av_transport_soap(
            "SetAVTransportURI",
            &[("CurrentURI", media_url), ("CurrentURIMetaData", &didl)],
        );
        self.post_soap(ctrl, &set_uri).await?;
        Ok(())
    }

    /// Sends `AVTransport:1#Pause`.
    pub async fn pause(&self, device: &CastDeviceInfo) -> BridgeResult<()> {
        let ctrl = device
            .av_transport_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing AVTransport URL".into()))?;
        self.post_soap(ctrl, &build_av_transport_soap("Pause", &[]))
            .await?;
        Ok(())
    }

    /// Sends `AVTransport:1#Play`.
    pub async fn play(&self, device: &CastDeviceInfo) -> BridgeResult<()> {
        let ctrl = device
            .av_transport_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing AVTransport URL".into()))?;
        self.post_soap(ctrl, &build_av_transport_soap("Play", &[("Speed", "1")]))
            .await?;
        Ok(())
    }

    /// Sends `AVTransport:1#Stop`.
    pub async fn stop(&self, device: &CastDeviceInfo) -> BridgeResult<()> {
        let ctrl = device
            .av_transport_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing AVTransport URL".into()))?;
        self.post_soap(ctrl, &build_av_transport_soap("Stop", &[]))
            .await?;
        Ok(())
    }

    /// Sends `AVTransport:1#Seek` with `REL_TIME` target.
    pub async fn seek(&self, device: &CastDeviceInfo, seconds: f64) -> BridgeResult<()> {
        let ctrl = device
            .av_transport_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing AVTransport URL".into()))?;
        let target = format_upnp_time(seconds);
        let soap = build_av_transport_soap("Seek", &[("Unit", "REL_TIME"), ("Target", &target)]);
        self.post_soap(ctrl, &soap).await?;
        Ok(())
    }

    /// Queries `GetTransportInfo` + `GetPositionInfo` matching `dlnaGetPlaybackState`.
    pub async fn get_playback_state(
        &self,
        device: &CastDeviceInfo,
    ) -> BridgeResult<DlnaPlaybackState> {
        let ctrl = device
            .av_transport_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing AVTransport URL".into()))?;
        let transport_xml = self
            .post_soap(ctrl, &build_av_transport_soap("GetTransportInfo", &[]))
            .await?;
        let position_xml = self
            .post_soap(ctrl, &build_av_transport_soap("GetPositionInfo", &[]))
            .await?;
        let state = extract_xml_tag(&transport_xml, "CurrentTransportState").unwrap_or_default();
        let pos = extract_xml_tag(&position_xml, "RelTime")
            .and_then(|s| parse_upnp_time(&s))
            .unwrap_or(0.0);
        let dur = extract_xml_tag(&position_xml, "TrackDuration")
            .and_then(|s| parse_upnp_time(&s))
            .unwrap_or(0.0);
        Ok(DlnaPlaybackState {
            ended: state == "STOPPED",
            state,
            position_seconds: pos,
            duration_seconds: dur,
        })
    }

    /// Sends `RenderingControl:1#SetVolume` (`0..=100` integer volume scaled from `0.0..=1.0`).
    pub async fn set_volume(&self, device: &CastDeviceInfo, volume_0_1: f64) -> BridgeResult<()> {
        let ctrl = device
            .rendering_control_url
            .as_deref()
            .ok_or_else(|| BridgeError::InvalidArgument("missing RenderingControl URL".into()))?;
        let vol = ((volume_0_1.clamp(0.0, 1.0) * 100.0).round() as u32).to_string();
        let soap = build_rendering_control_soap("SetVolume", &[("DesiredVolume", &vol)]);
        self.post_soap(ctrl, &soap).await?;
        Ok(())
    }
}

/// Prepared CUE / sub-track WAV segment exported on disk (`CastPcmSegments`).
#[derive(Debug)]
pub struct PreparedCastSegment {
    path: PathBuf,
}

impl PreparedCastSegment {
    /// Returns the filesystem path of the exported temporary WAV file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PreparedCastSegment {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Exports `[start_seconds, end_seconds]` sub-track CUE audio segments to WAV via `tae::Engine`.
pub fn prepare_cue_wav_segment(
    source: &str,
    output_dir: &Path,
    start_seconds: f64,
    end_seconds: f64,
    virtual_pregap_seconds: f64,
) -> BridgeResult<PreparedCastSegment> {
    std::fs::create_dir_all(output_dir)?;
    let filename = format!("cast-segment-{}.wav", uuid::Uuid::new_v4());
    let output_path = output_dir.join(filename);
    Engine::render_pcm_segment_to_file(
        source,
        &output_path,
        start_seconds,
        end_seconds,
        virtual_pregap_seconds,
    )?;
    Ok(PreparedCastSegment { path: output_path })
}

// ---------------------------------------------------------------------------
// Pure-Rust mDNS DNS-SD Builder & Parser
// ---------------------------------------------------------------------------

/// Parsed Chromecast mDNS announcement record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdnsCastRecord {
    pub address: String,
    pub port: u16,
    pub friendly_name: String,
    pub model: String,
    pub service_instance: String,
}

/// Parsed `_twilight-core._tcp.local` DNS-SD service record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdnsCoreRecord {
    pub address: String,
    pub port: u16,
    pub server_id: String,
    pub display_name: String,
    pub protocol_version: String,
    pub bridge_enabled: bool,
    pub pairing_mode: String,
}

/// Builds a standard DNS/mDNS PTR query packet for `service` (e.g. `_googlecast._tcp.local`).
#[must_use]
pub fn build_mdns_ptr_query(service: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&[
        0x00, 0x00, // ID = 0 (mDNS)
        0x00, 0x00, // Flags = standard query
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT = 0
        0x00, 0x00, // NSCOUNT = 0
        0x00, 0x00, // ARCOUNT = 0
    ]);
    write_dns_name(&mut pkt, service);
    pkt.extend_from_slice(&[0x00, 0x0c]); // QTYPE = PTR (12)
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS = IN (1)
    pkt
}

const TWILIGHT_CORE_SERVICE: &str = "_twilight-core._tcp.local";

/// Service instance and host names a Core is advertised under.
fn twilight_core_mdns_names(server_id: &str) -> (String, String) {
    let short_id = &server_id[..server_id.len().min(8)];
    (
        format!("Twilight {short_id}.{TWILIGHT_CORE_SERVICE}"),
        format!("twilight-{server_id}.local"),
    )
}

/// Whether an mDNS packet asks for a record of [`build_twilight_core_mdns_response`].
///
/// Responses never do. They carry the same names, and a host also receives its own multicasts,
/// so answering a response would never end.
#[must_use]
pub(crate) fn is_twilight_core_mdns_query(msg: &[u8], server_id: &str) -> bool {
    // The response bit and the opcode are zero in a standard query.
    if msg.len() < 12 || msg[2] & 0xf8 != 0 {
        return false;
    }
    let (instance_name, host_name) = twilight_core_mdns_names(server_id);
    let mut offset = 12;
    for _ in 0..u16::from_be_bytes([msg[4], msg[5]]) {
        let (name, after_name) = read_dns_name(msg, offset);
        let Some(&[type_hi, type_lo, class_hi, class_lo]) =
            msg.get(after_name..).and_then(|rest| rest.first_chunk::<4>())
        else {
            return false;
        };
        offset = after_name + 4;
        let qtype = u16::from_be_bytes([type_hi, type_lo]);
        // The top bit of the class only asks for a unicast reply.
        let qclass = u16::from_be_bytes([class_hi, class_lo]) & 0x7fff;
        let asks_for = |owner: &str, types: &[u16]| {
            name.eq_ignore_ascii_case(owner) && (qtype == 255 || types.contains(&qtype))
        };
        if matches!(qclass, 1 | 255)
            && (asks_for(TWILIGHT_CORE_SERVICE, &[12 /* PTR */])
                || asks_for(&instance_name, &[16 /* TXT */, 33 /* SRV */])
                || asks_for(&host_name, &[1 /* A */]))
        {
            return true;
        }
    }
    false
}

/// Builds an mDNS authoritative response packet announcing `_twilight-core._tcp.local` with
/// PTR + SRV + TXT (`id`, `name`, `v=1`, `bridge=1`, `pair=<pairing_mode>`) + A record.
#[must_use]
pub fn build_twilight_core_mdns_response(
    server_id: &str,
    display_name: &str,
    port: u16,
    pairing_mode: &str,
    ipv4: Ipv4Addr,
) -> Vec<u8> {
    let (instance_name, host_name) = twilight_core_mdns_names(server_id);

    let mut pkt = Vec::with_capacity(256);
    pkt.extend_from_slice(&[
        0x00, 0x00, // ID
        0x84, 0x00, // QR=1, AA=1 authoritative response
        0x00, 0x00, // QDCOUNT
        0x00, 0x04, // ANCOUNT = 4 (PTR, SRV, TXT, A)
        0x00, 0x00, // NSCOUNT
        0x00, 0x00, // ARCOUNT
    ]);

    // 1. PTR
    write_dns_rr_header(&mut pkt, TWILIGHT_CORE_SERVICE, 12, 0x0001, 120);
    let mut ptr_rdata = Vec::new();
    write_dns_name(&mut ptr_rdata, &instance_name);
    pkt.extend_from_slice(&(ptr_rdata.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&ptr_rdata);

    // 2. SRV
    write_dns_rr_header(&mut pkt, &instance_name, 33, 0x8001, 120);
    let mut srv_rdata = Vec::new();
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // priority
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // weight
    srv_rdata.extend_from_slice(&port.to_be_bytes());
    write_dns_name(&mut srv_rdata, &host_name);
    pkt.extend_from_slice(&(srv_rdata.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&srv_rdata);

    // 3. TXT
    write_dns_rr_header(&mut pkt, &instance_name, 16, 0x8001, 120);
    let trimmed_name: String = display_name.chars().take(80).collect();
    let pairs = [
        format!("id={server_id}"),
        format!("name={trimmed_name}"),
        "v=1".to_string(),
        "bridge=1".to_string(),
        format!("pair={pairing_mode}"),
    ];
    let mut txt_rdata = Vec::new();
    for pair in &pairs {
        let bytes = pair.as_bytes();
        let len = bytes.len().min(255);
        txt_rdata.push(len as u8);
        txt_rdata.extend_from_slice(&bytes[..len]);
    }
    pkt.extend_from_slice(&(txt_rdata.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&txt_rdata);

    // 4. A
    write_dns_rr_header(&mut pkt, &host_name, 1, 0x8001, 120);
    pkt.extend_from_slice(&4u16.to_be_bytes());
    pkt.extend_from_slice(&ipv4.octets());

    pkt
}

fn write_dns_rr_header(pkt: &mut Vec<u8>, name: &str, rtype: u16, rclass: u16, ttl: u32) {
    write_dns_name(pkt, name);
    pkt.extend_from_slice(&rtype.to_be_bytes());
    pkt.extend_from_slice(&rclass.to_be_bytes());
    pkt.extend_from_slice(&ttl.to_be_bytes());
}

fn write_dns_name(out: &mut Vec<u8>, fqdn: &str) {
    for label in fqdn.trim_end_matches('.').split('.') {
        if label.is_empty() {
            continue;
        }
        let bytes = label.as_bytes();
        let len = bytes.len().min(63);
        out.push(len as u8);
        out.extend_from_slice(&bytes[..len]);
    }
    out.push(0);
}

#[derive(Debug, Default)]
struct ParsedMdnsRecords {
    ptrs: Vec<(String, String)>,
    srvs: HashMap<String, (u16, String)>,
    txts: HashMap<String, HashMap<String, String>>,
    addrs: HashMap<String, String>,
}

/// Parses an mDNS response packet extracting Chromecast `_googlecast._tcp.local` devices.
#[must_use]
pub fn parse_mdns_cast_response(msg: &[u8], fallback_address: &str) -> Vec<MdnsCastRecord> {
    let records = parse_mdns_sections(msg);
    let mut targets: Vec<String> = records
        .ptrs
        .iter()
        .filter(|(owner, _)| owner.contains("_googlecast._tcp"))
        .map(|(_, target)| target.clone())
        .collect();
    if targets.is_empty() {
        targets.extend(records.srvs.keys().cloned());
    }

    let mut out = Vec::new();
    for service in targets {
        if !service.contains("googlecast") && !records.srvs.contains_key(&service) {
            continue;
        }
        let srv = records.srvs.get(&service);
        let txt = records.txts.get(&service);
        let address = srv
            .and_then(|(_, host)| records.addrs.get(host).cloned())
            .filter(|s| !s.is_empty())
            .or_else(|| (!fallback_address.is_empty()).then(|| fallback_address.to_string()));
        let Some(address) = address else {
            continue;
        };
        let friendly_name = txt
            .and_then(|m| m.get("fn").or_else(|| m.get("md")).cloned())
            .unwrap_or_else(|| {
                service
                    .split('.')
                    .next()
                    .unwrap_or("Chromecast")
                    .to_string()
            });
        let model = txt
            .and_then(|m| m.get("md").cloned())
            .unwrap_or_else(|| "Chromecast".to_string());
        out.push(MdnsCastRecord {
            address,
            port: srv.map_or(CAST_DEFAULT_PORT, |(p, _)| *p),
            friendly_name,
            model,
            service_instance: service,
        });
    }
    out
}

/// Parses an mDNS response packet extracting `_twilight-core._tcp.local` server advertisements.
#[must_use]
pub fn parse_mdns_core_response(msg: &[u8], fallback_address: &str) -> Vec<MdnsCoreRecord> {
    let records = parse_mdns_sections(msg);
    let mut targets: Vec<String> = records
        .ptrs
        .iter()
        .filter(|(owner, _)| owner.contains("_twilight-core._tcp"))
        .map(|(_, target)| target.clone())
        .collect();
    if targets.is_empty() {
        targets.extend(
            records
                .srvs
                .keys()
                .filter(|k| k.contains("_twilight-core._tcp"))
                .cloned(),
        );
    }

    let mut out = Vec::new();
    for service in targets {
        let Some((port, host)) = records.srvs.get(&service) else {
            continue;
        };
        let Some(txt) = records.txts.get(&service) else {
            continue;
        };
        let Some(server_id) = txt.get("id").cloned() else {
            continue;
        };
        let address = records
            .addrs
            .get(host)
            .cloned()
            .unwrap_or_else(|| fallback_address.to_string());
        out.push(MdnsCoreRecord {
            address,
            port: *port,
            server_id,
            display_name: txt
                .get("name")
                .cloned()
                .unwrap_or_else(|| "Twilight Echo".into()),
            protocol_version: txt.get("v").cloned().unwrap_or_else(|| "1".into()),
            bridge_enabled: txt.get("bridge").is_some_and(|v| v == "1"),
            pairing_mode: txt
                .get("pair")
                .cloned()
                .unwrap_or_else(|| "approval-v2".into()),
        });
    }
    out
}

fn parse_mdns_sections(msg: &[u8]) -> ParsedMdnsRecords {
    let mut out = ParsedMdnsRecords::default();
    if msg.len() < 12 {
        return out;
    }
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let ancount = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let nscount = u16::from_be_bytes([msg[8], msg[9]]) as usize;
    let arcount = u16::from_be_bytes([msg[10], msg[11]]) as usize;

    let mut offset = 12;
    for _ in 0..qdcount {
        let (_, next) = read_dns_name(msg, offset);
        if next + 4 > msg.len() {
            return out;
        }
        offset = next + 4;
    }

    let total_rr = ancount + nscount + arcount;
    for _ in 0..total_rr {
        if offset >= msg.len() {
            break;
        }
        let (owner, after_name) = read_dns_name(msg, offset);
        let owner_lower = owner.to_ascii_lowercase();
        if after_name + 10 > msg.len() {
            break;
        }
        let rtype = u16::from_be_bytes([msg[after_name], msg[after_name + 1]]);
        let rdlength = u16::from_be_bytes([msg[after_name + 8], msg[after_name + 9]]) as usize;
        offset = after_name + 10;
        if offset + rdlength > msg.len() {
            break;
        }
        let rdata_start = offset;
        let rdata = &msg[offset..offset + rdlength];
        match rtype {
            12 /* PTR */ => {
                let (target, _) = read_dns_name(msg, rdata_start);
                out.ptrs.push((owner_lower, target.to_ascii_lowercase()));
            }
            33 /* SRV */ if rdata.len() >= 6 => {
                let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                let (target, _) = read_dns_name(msg, rdata_start + 6);
                out.srvs.insert(owner_lower, (port, target.to_ascii_lowercase()));
            }
            16 /* TXT */ => {
                out.txts.insert(owner_lower, parse_dns_txt(rdata));
            }
            1 /* A */ if rdata.len() >= 4 => {
                let ip = format!("{}.{}.{}.{}", rdata[0], rdata[1], rdata[2], rdata[3]);
                out.addrs.insert(owner_lower, ip);
            }
            _ => {}
        }
        offset += rdlength;
    }
    out
}

fn parse_dns_txt(rdata: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut i = 0;
    while i < rdata.len() {
        let len = rdata[i] as usize;
        i += 1;
        if len == 0 || i + len > rdata.len() {
            break;
        }
        let pair = String::from_utf8_lossy(&rdata[i..i + len]);
        i += len;
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

fn read_dns_name(msg: &[u8], mut offset: usize) -> (String, usize) {
    read_dns_name_depth(msg, &mut offset, 0)
}

fn read_dns_name_depth(msg: &[u8], offset: &mut usize, depth: u8) -> (String, usize) {
    if depth > 16 {
        return (String::new(), *offset);
    }
    let mut labels = Vec::new();
    let mut jumped = false;
    let mut next = *offset;
    let mut pos = *offset;
    let mut guard = 0usize;

    while guard < 64 && pos < msg.len() {
        guard += 1;
        let len = msg[pos];
        if len == 0 {
            if !jumped {
                next = pos + 1;
            }
            break;
        }
        if (len & 0xc0) == 0xc0 {
            if pos + 1 >= msg.len() {
                break;
            }
            let ptr = (usize::from(len & 0x3f) << 8) | usize::from(msg[pos + 1]);
            if !jumped {
                next = pos + 2;
            }
            let mut ptr_pos = ptr;
            let (nested, _) = read_dns_name_depth(msg, &mut ptr_pos, depth + 1);
            if !nested.is_empty() {
                labels.push(nested);
            }
            break;
        }
        pos += 1;
        let l = usize::from(len);
        if pos + l > msg.len() {
            break;
        }
        labels.push(String::from_utf8_lossy(&msg[pos..pos + l]).into_owned());
        pos += l;
        if !jumped {
            next = pos;
        }
        let _ = &mut jumped;
    }
    (labels.join("."), next)
}

/// Discovers Chromecast targets on the local LAN via UDP mDNS multicast (`224.0.0.251:5353`)
/// over a bounded discovery window (default 2.5 seconds).
pub async fn discover_chromecasts(window: Duration) -> BridgeResult<Vec<CastDeviceInfo>> {
    tokio::task::spawn_blocking(move || -> BridgeResult<Vec<CastDeviceInfo>> {
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        sock.set_reuse_address(true)?;
        sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0).into())?;
        sock.set_multicast_ttl_v4(255)?;
        let _ = sock.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), &Ipv4Addr::UNSPECIFIED);
        sock.set_read_timeout(Some(Duration::from_millis(200)))?;

        let std_sock: UdpSocket = sock.into();
        let query = build_mdns_ptr_query("_googlecast._tcp.local");
        let _ = std_sock.send_to(&query, MDNS_MULTICAST_ADDR);

        let deadline = std::time::Instant::now() + window;
        let mut by_addr: HashMap<String, CastDeviceInfo> = HashMap::new();
        let mut buf = [0u8; 4096];
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);

        while std::time::Instant::now() < deadline {
            match std_sock.recv_from(&mut buf) {
                Ok((len, src)) => {
                    let fallback = src.ip().to_string();
                    for rec in parse_mdns_cast_response(&buf[..len], &fallback) {
                        let key = format!("cast:{}:{}", rec.address, rec.port);
                        by_addr.insert(
                            key.clone(),
                            CastDeviceInfo {
                                usn: key,
                                friendly_name: rec.friendly_name,
                                location: format!("cast://{}:{}", rec.address, rec.port),
                                manufacturer: "Google".into(),
                                model_name: rec.model,
                                av_transport_url: None,
                                rendering_control_url: None,
                                last_seen_at_ms: now_ms,
                                protocol: CastProtocol::Chromecast,
                                host: Some(rec.address),
                                port: Some(rec.port),
                            },
                        );
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }
        Ok(by_addr.into_values().collect())
    })
    .await
    .map_err(|e| BridgeError::Protocol(format!("mDNS discovery join error: {e}")))?
}

// ---------------------------------------------------------------------------
// Cast v2 Protobuf Codec & TLS `:8009` Session Client
// ---------------------------------------------------------------------------

/// Decoded Google Cast v2 `CastMessage` protobuf payload (UTF-8 string JSON subset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastMessage {
    pub source_id: String,
    pub destination_id: String,
    pub namespace: String,
    pub payload_utf8: String,
}

/// Encodes a [`CastMessage`] into protobuf wire format (fields 1..=6 matching `chromecastClient.ts`).
#[must_use]
pub fn encode_cast_message(msg: &CastMessage) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        8 + msg.source_id.len()
            + msg.destination_id.len()
            + msg.namespace.len()
            + msg.payload_utf8.len(),
    );
    // Field 1: protocol_version = CASTV2_1_0 (0), wire varint
    out.extend_from_slice(&[0x08, 0x00]);
    encode_proto_str(2, &msg.source_id, &mut out);
    encode_proto_str(3, &msg.destination_id, &mut out);
    encode_proto_str(4, &msg.namespace, &mut out);
    // Field 5: payload_type = STRING (0), wire varint
    out.extend_from_slice(&[0x28, 0x00]);
    encode_proto_str(6, &msg.payload_utf8, &mut out);
    out
}

/// Decodes a Cast v2 `CastMessage` protobuf buffer.
pub fn decode_cast_message(buf: &[u8]) -> BridgeResult<CastMessage> {
    let mut pos = 0;
    let mut source_id = String::new();
    let mut destination_id = String::new();
    let mut namespace = String::new();
    let mut payload_utf8 = String::new();

    while pos < buf.len() {
        let tag = read_varint(buf, &mut pos)?;
        let field = tag >> 3;
        let wire = tag & 0x7;
        match wire {
            0 => {
                let _ = read_varint(buf, &mut pos)?;
            }
            2 => {
                let len = read_varint(buf, &mut pos)? as usize;
                if pos + len > buf.len() {
                    return Err(BridgeError::Protocol(
                        "truncated CastMessage string field".into(),
                    ));
                }
                let text = std::str::from_utf8(&buf[pos..pos + len])
                    .map_err(|e| {
                        BridgeError::Protocol(format!("invalid UTF-8 in CastMessage: {e}"))
                    })?
                    .to_string();
                pos += len;
                match field {
                    2 => source_id = text,
                    3 => destination_id = text,
                    4 => namespace = text,
                    6 => payload_utf8 = text,
                    _ => {}
                }
            }
            _ => break,
        }
    }
    Ok(CastMessage {
        source_id,
        destination_id,
        namespace,
        payload_utf8,
    })
}

fn encode_proto_str(field_num: u32, val: &str, out: &mut Vec<u8>) {
    let tag = (field_num << 3) | 2;
    encode_varint(tag, out);
    encode_varint(val.len() as u32, out);
    out.extend_from_slice(val.as_bytes());
}

fn encode_varint(mut v: u32, out: &mut Vec<u8>) {
    while v > 0x7f {
        out.push(((v & 0x7f) as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(buf: &[u8], pos: &mut usize) -> BridgeResult<u32> {
    let mut result = 0u32;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 35 {
        let byte = buf[*pos];
        *pos += 1;
        result |= u32::from(byte & 0x7f) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err(BridgeError::Protocol("malformed protobuf varint".into()))
}

type CastReplies=Arc<Mutex<HashMap<u64,CastWaiter>>>;
struct CastWaiter{from:String,namespace:String,reply:oneshot::Sender<serde_json::Value>}
struct CastRequest{replies:CastReplies,id:u64}
impl Drop for CastRequest{fn drop(&mut self){self.replies.lock().remove(&self.id);}}
#[derive(Clone)]struct ConfirmedMedia{id:u64,content:String}
/// Active Chromecast Cast v2 TLS session with automatic 5s `PING`/`PONG` heartbeat.
pub struct ChromecastClient {
    out_tx: mpsc::Sender<CastMessage>,
    request_seq: AtomicU64,
    pending_replies: CastReplies,
    transport_id: Arc<Mutex<Option<String>>>,
    receiver_session_id: Arc<Mutex<Option<String>>>,
    media_session_id: Arc<Mutex<Option<ConfirmedMedia>>>,
    media_lane:tokio::sync::Mutex<()>,
    closed: Arc<AtomicBool>,
    tasks: Vec<JoinHandle<()>>,
}

impl ChromecastClient {
    /// Connects via TLSv1.2+ to `<host>:<port>`, sends `tp.connection` `CONNECT` + initial `PING`,
    /// and starts the 5s `tp.heartbeat` PING loop.
    pub async fn connect(host: &str, port: u16) -> BridgeResult<Self> {
        let cfg = insecure_lan_client_config()?;
        let connector = TlsConnector::from(cfg);
        let tcp = TcpStream::connect(format!("{host}:{port}")).await?;
        let _ = tcp.set_nodelay(true);
        let server_name = ServerName::try_from("localhost")
            .map_err(|e| BridgeError::Tls(format!("invalid server name: {e}")))?;
        let tls = connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| BridgeError::Tls(format!("Chromecast TLS connect error: {e}")))?;

        let (mut reader, mut writer) = tokio::io::split(tls);
        let (out_tx, mut out_rx) = mpsc::channel::<CastMessage>(64);
        let pending_replies:CastReplies=Default::default();
        let transport_id = Arc::new(Mutex::new(None));
        let receiver_session_id = Arc::new(Mutex::new(None));
        let media_session_id = Arc::new(Mutex::new(None));
        let closed = Arc::new(AtomicBool::new(false));

        let closed_w = Arc::clone(&closed);
        let writer_task = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                let encoded = encode_cast_message(&msg);
                let len = (encoded.len() as u32).to_be_bytes();
                if writer.write_all(&len).await.is_err()
                    || writer.write_all(&encoded).await.is_err()
                    || writer.flush().await.is_err()
                {
                    closed_w.store(true, Ordering::Release);
                    break;
                }
            }
        });

        let pending_r = Arc::clone(&pending_replies);
        let out_tx_r = out_tx.clone();
        let closed_r = Arc::clone(&closed);
        let reader_task = tokio::spawn(async move {
            let mut len_buf = [0u8; 4];
            while !closed_r.load(Ordering::Acquire) {
                if reader.read_exact(&mut len_buf).await.is_err() {
                    break;
                }
                let frame_len = u32::from_be_bytes(len_buf) as usize;
                if frame_len == 0 || frame_len > 1024 * 1024 {
                    break;
                }
                let mut body = vec![0u8; frame_len];
                if reader.read_exact(&mut body).await.is_err() {
                    break;
                }
                let Ok(msg) = decode_cast_message(&body) else {
                    continue;
                };
                let Ok(val) = serde_json::from_str::<serde_json::Value>(&msg.payload_utf8) else {
                    continue;
                };
                if msg.namespace == CAST_NS_HEARTBEAT
                    && val.get("type").and_then(serde_json::Value::as_str) == Some("PING")
                {
                    let _ = out_tx_r
                        .send(CastMessage {
                            source_id: "sender-0".into(),
                            destination_id: "receiver-0".into(),
                            namespace: CAST_NS_HEARTBEAT.into(),
                            payload_utf8: r#"{"type":"PONG"}"#.into(),
                        })
                        .await;
                    continue;
                }
                if let Some(id)=val["requestId"].as_u64(){
                    let mut table=pending_r.lock();
                    if table.get(&id).is_some_and(|w|w.from==msg.source_id && w.namespace==msg.namespace && msg.destination_id=="sender-0") && let Some(waiter)=table.remove(&id){let _=waiter.reply.send(val);}
                }
            }
            pending_r.lock().clear();
            closed_r.store(true, Ordering::Release);
        });

        let hb_tx = out_tx.clone();
        let closed_hb = Arc::clone(&closed);
        let heartbeat_task = tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_secs(CAST_HEARTBEAT_INTERVAL_SECS));
            while !closed_hb.load(Ordering::Acquire) {
                interval.tick().await;
                if hb_tx
                    .send(CastMessage {
                        source_id: "sender-0".into(),
                        destination_id: "receiver-0".into(),
                        namespace: CAST_NS_HEARTBEAT.into(),
                        payload_utf8: r#"{"type":"PING"}"#.into(),
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        let client = Self {
            out_tx,
            request_seq: AtomicU64::new(1),
            pending_replies,
            transport_id,
            receiver_session_id,
            media_session_id,
            media_lane:Default::default(),
            closed,
            tasks: vec![writer_task, reader_task, heartbeat_task],
        };

        client
            .send_json(
                "sender-0",
                "receiver-0",
                CAST_NS_CONNECTION,
                serde_json::json!({ "type": "CONNECT", "origin": {} }),
            )
            .await?;

        Ok(client)
    }

    async fn send_json(
        &self,
        source_id: &str,
        destination_id: &str,
        namespace: &str,
        payload: serde_json::Value,
    ) -> BridgeResult<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BridgeError::Protocol("Chromecast session closed".into()));
        }
        self.out_tx
            .send(CastMessage {
                source_id: source_id.to_string(),
                destination_id: destination_id.to_string(),
                namespace: namespace.to_string(),
                payload_utf8: serde_json::to_string(&payload)?,
            })
            .await
            .map_err(|_| BridgeError::Protocol("Chromecast outbox closed".into()))
    }

    async fn request_json(
        &self,
        destination_id: &str,
        namespace: &str,
        mut payload: serde_json::Value,
    ) -> BridgeResult<serde_json::Value> {
        let req_id = self.request_seq.fetch_add(1, Ordering::Relaxed);
        payload["requestId"] = serde_json::json!(req_id);
        let (tx, rx) = oneshot::channel();
        self.pending_replies.lock().insert(req_id,CastWaiter{from:destination_id.into(),namespace:namespace.into(),reply:tx});
        let _pending=CastRequest{replies:self.pending_replies.clone(),id:req_id};
        self.send_json("sender-0", destination_id, namespace, payload)
            .await?;
        let result=tokio::time::timeout(Duration::from_secs(DLNA_SOAP_TIMEOUT_SECS), rx)
            .await
            .map_err(|_| BridgeError::Timeout("Chromecast reply timed out".into()))?
            .map_err(|_| BridgeError::Protocol("Chromecast reply channel dropped".into()))?;
        match result["type"].as_str(){
           Some(code @ ("INVALID_REQUEST"|"LOAD_FAILED"|"LOAD_CANCELLED"|"LAUNCH_ERROR"|"ERROR"))=>Err(BridgeError::Protocol(format!("Chromecast {code}"))),
           _=>Ok(result)
        }
    }

    /// Launches the Default Media Receiver (`CC1AD845`) and connects virtual media transport channel.
    pub async fn launch_default_receiver(&self) -> BridgeResult<(String, String)> {
        let reply = self
            .request_json(
                "receiver-0",
                CAST_NS_RECEIVER,
                serde_json::json!({
                    "type": "LAUNCH",
                    "appId": CAST_DEFAULT_RECEIVER_APP_ID,
                }),
            )
            .await?;
        let app=reply["status"]["applications"].as_array().filter(|_|reply["type"]=="RECEIVER_STATUS").and_then(|apps|apps.iter().find(|a|a["appId"]==CAST_DEFAULT_RECEIVER_APP_ID))
            .ok_or_else(||BridgeError::Protocol("Chromecast did not launch the Default Media Receiver".into()))?;
        let t_id=app["transportId"].as_str().filter(|s|!s.is_empty()).ok_or_else(||BridgeError::Protocol("Chromecast LAUNCH missing transportId".into()))?.to_owned();
        let s_id=app["sessionId"].as_str().filter(|s|!s.is_empty()).ok_or_else(||BridgeError::Protocol("Chromecast LAUNCH missing sessionId".into()))?.to_owned();
        if self.receiver_session_id.lock().as_ref()!=Some(&s_id){*self.media_session_id.lock()=None;}
        *self.transport_id.lock()=Some(t_id.clone());*self.receiver_session_id.lock()=Some(s_id.clone());
        self.send_json(
            "sender-0",
            &t_id,
            CAST_NS_CONNECTION,
            serde_json::json!({ "type": "CONNECT", "origin": {} }),
        )
        .await?;
        Ok((t_id, s_id))
    }

    /// Loads an audio stream URL into the active Default Media Receiver app (`com.google.cast.media`).
    pub async fn load_media(
        &self,
        content_id: &str,
        content_type: &str,
        title: &str,
        artist: &str,
        album: &str,
    ) -> BridgeResult<serde_json::Value> {
        self.load_media_at(content_id,content_type,title,artist,album,0.).await
    }
    /// Receivers seek on the presented track, never the parent disc's clock.
    pub async fn load_media_at(&self,content_id:&str,content_type:&str,title:&str,artist:&str,album:&str,position:f64)->BridgeResult<serde_json::Value>{
        self.load_media_with_state(content_id,content_type,title,artist,album,position,true).await
    }
    pub async fn load_media_with_state(&self,content_id:&str,content_type:&str,title:&str,artist:&str,album:&str,position:f64,autoplay:bool)->BridgeResult<serde_json::Value>{
        let _lane=self.media_lane.lock().await;
        let existing_transport = self.transport_id.lock().clone();
        let transport_id = match existing_transport {
            Some(id) => id,
            None => self.launch_default_receiver().await?.0,
        };
        let reply = self
            .request_json(
                &transport_id,
                CAST_NS_MEDIA,
                serde_json::json!({
                    "type": "LOAD",
                    "autoplay": autoplay, "currentTime":position.max(0.),
                    "media": {
                        "contentId": content_id,
                        "streamType": "BUFFERED",
                        "contentType": content_type,
                        "metadata": {
                            "type": 0,
                            "metadataType": 3,
                            "title": title,
                            "artist": artist,
                            "albumName": album
                        }
                    }
                }),
            )
            .await?;
        let previous=self.media_session_id.lock().clone();
        let rows=reply["status"].as_array().filter(|_|reply["type"]=="MEDIA_STATUS").ok_or_else(||BridgeError::Protocol("Chromecast LOAD missing media status".into()))?;
        let matches=rows.iter().filter_map(|row|{
            if row["playerState"]=="IDLE" && matches!(row["idleReason"].as_str(),Some("ERROR"|"CANCELLED"|"INTERRUPTED")){return None}
            let id=row["mediaSessionId"].as_u64().filter(|v|*v>0)?;
            if let Some(content)=row["media"]["contentId"].as_str(){return (content==content_id).then_some(id)}
            // A fresh session ID proves a LOAD even on receivers that omit media metadata.
            // An old ID alone cannot acknowledge a different recording.
            (!previous.as_ref().is_some_and(|old|old.id==id&&old.content!=content_id)).then_some(id)
        }).collect::<Vec<_>>();
        let [id]=matches.as_slice()else{return Err(BridgeError::Protocol("Chromecast did not confirm the requested media session".into()))};
        *self.media_session_id.lock()=Some(ConfirmedMedia{id:*id,content:content_id.into()});
        Ok(reply)
    }

    /// Sends `PLAY` on the active media session.
    pub async fn play(&self) -> BridgeResult<serde_json::Value> {
        self.send_media_command("PLAY", None).await
    }

    /// Sends `PAUSE` on the active media session.
    pub async fn pause(&self) -> BridgeResult<serde_json::Value> {
        self.send_media_command("PAUSE", None).await
    }

    /// Sends `SEEK` (`currentTime` in seconds) on the active media session.
    pub async fn seek(&self, seconds: f64) -> BridgeResult<serde_json::Value> {
        self.send_media_command(
            "SEEK",
            Some(("currentTime", serde_json::json!(seconds.max(0.0)))),
        )
        .await
    }

    /// Queries `GET_STATUS` on `com.google.cast.media`.
    pub async fn get_status(&self) -> BridgeResult<serde_json::Value> {
        let _lane=self.media_lane.lock().await;
        let transport_id = self
            .transport_id
            .lock()
            .clone()
            .ok_or_else(|| BridgeError::Protocol("no Chromecast transport session".into()))?;
        let response=self.request_json(
            &transport_id,
            CAST_NS_MEDIA,
            serde_json::json!({ "type": "GET_STATUS" }),
        )
        .await?;
        let current=self.media_session_id.lock().clone();
        if let Some(media)=current{return Self::status_for(response,media.id,true)}
        // Status queries before the first LOAD are read-only and do not adopt a receiver's media.
        if response["type"]=="MEDIA_STATUS" && response["status"].is_array(){Ok(response)}
        else{Err(BridgeError::Protocol("Chromecast missing media status".into()))}
    }

    async fn send_media_command(
        &self,
        cmd_type: &str,
        extra: Option<(&str, serde_json::Value)>,
    ) -> BridgeResult<serde_json::Value> {
        let _lane=self.media_lane.lock().await;
        let transport_id = self.transport_id.lock().clone().ok_or_else(|| {
            BridgeError::Protocol("no active Chromecast transport session".into())
        })?;
        let media_session_id = self
            .media_session_id
            .lock().as_ref().map(|media|media.id)
            .ok_or_else(|| BridgeError::Protocol("no active Chromecast mediaSessionId".into()))?;
        let mut msg = serde_json::json!({
            "type": cmd_type,
            "mediaSessionId": media_session_id,
        });
        if let Some((k, v)) = extra {
            msg[k] = v;
        }
        let reply=self.request_json(&transport_id, CAST_NS_MEDIA, msg).await?;
        Self::status_for(reply,media_session_id,false)
    }
    fn status_for(mut reply:serde_json::Value,id:u64,allow_empty:bool)->BridgeResult<serde_json::Value>{
        let entries=reply["status"].as_array().filter(|_|reply["type"]=="MEDIA_STATUS").ok_or_else(||BridgeError::Protocol("Chromecast missing media status".into()))?;
        if allow_empty && entries.is_empty(){return Ok(reply)}
        let row=entries.iter().find(|r|r["mediaSessionId"].as_u64()==Some(id)).cloned().ok_or_else(||BridgeError::Protocol("Chromecast status belongs to another media session".into()))?;
        reply["status"]=serde_json::json!([row]);Ok(reply)
    }

    /// Sets Chromecast receiver volume (`0.0..=1.0`).
    pub async fn set_volume(&self, level: f64) -> BridgeResult<()> {
        let req_id = self.request_seq.fetch_add(1, Ordering::Relaxed);
        self.send_json(
            "sender-0",
            "receiver-0",
            CAST_NS_RECEIVER,
            serde_json::json!({
                "type": "SET_VOLUME",
                "requestId": req_id,
                "volume": { "level": level.clamp(0.0, 1.0), "muted": false }
            }),
        )
        .await
    }

    /// Crash-safe `STOP`: sends `STOP` bound to the exact active `receiverSessionId` before clearing.
    pub async fn stop(&self) -> BridgeResult<()> {
        let _lane=self.media_lane.lock().await;
        let active_session_id = self
            .receiver_session_id
            .lock()
            .clone()
            .filter(|s| !s.is_empty());
        if let Some(session_id) = active_session_id {
            let reply=self
                .request_json(
                    "receiver-0",
                    CAST_NS_RECEIVER,
                    serde_json::json!({
                        "type": "STOP",
                        "sessionId": session_id
                    }),
                )
                .await?;
            if reply["type"]!="RECEIVER_STATUS" || reply["status"]["applications"].as_array().is_some_and(|a|a.iter().any(|v|v["sessionId"]==session_id)){
                return Err(BridgeError::Protocol("Chromecast did not confirm receiver STOP".into()));
            }
        }
        *self.media_session_id.lock() = None;
        *self.receiver_session_id.lock() = None;
        *self.transport_id.lock() = None;
        Ok(())
    }

    /// Gracefully stops session and cancels heartbeat/reader tasks.
    pub async fn close(&mut self) {
        let _ = self.stop().await;
        self.closed.store(true, Ordering::Release);
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

impl Drop for ChromecastClient {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}
