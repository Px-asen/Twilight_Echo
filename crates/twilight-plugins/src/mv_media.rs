//! The player receives typed capabilities, not the URLs and Referer returned by providers.
//! The only way to consume a capability is a bounded media read; it cannot forward cookies,
//! authenticate to arbitrary endpoints or open a local file.
use crate::{
    error::{PluginError, Result},
    proxy::{ProxyAwareHttpClient, is_loopback_host},
};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;
use std::{
    fmt, io,
    net::IpAddr,
    time::{Duration, Instant},
};
use url::Url;

#[path = "mv_reader.rs"]
mod reader;
pub use reader::{MediaRangeFailure, MediaReader, media_http_status};
#[path="cover_media.rs"] pub mod cover;

pub(crate) struct MediaDns;
fn public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..32).contains(&b))
                || (a == 192 && (b == 168 || b == 0 || (b == 88 && c == 99)))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            s[0] & 0xe000 == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] == 0xdb8 || s[1] < 0x0200))
        }
    }
}
/// TUN proxies (Clash, Mihomo, sing-box, Surge) answer DNS with placeholder addresses from
/// 198.18.0.0/15 and connect to the real host themselves. The range is reserved for benchmarking,
/// so accept it as a resolver answer; `checked_url` still rejects it written into a link.
fn resolved_ip(ip: IpAddr) -> bool {
    public_ip(ip)
        || matches!(ip.to_canonical(), IpAddr::V4(v4) if matches!(v4.octets(), [198, 18 | 19, ..]))
}
impl Resolve for MediaDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            // The checked addresses are the actual connector inputs, not a separate DNS preflight.
            let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|a| resolved_ip(a.ip()))
                .collect();
            if addresses.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "no public MV address",
                )
                .into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}
pub(crate) fn checked_url(url: Url) -> Option<Url> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let h = url.host_str()?.trim_end_matches('.');
    if is_loopback_host(h)
        || h.ends_with(".local")
        || h == "local"
        || h.trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| !public_ip(ip))
    {
        return None;
    }
    Some(url)
}
fn parse(value: &str) -> Option<Url> {
    let s = value.trim();
    checked_url(if s.starts_with("//") {
        Url::parse(&format!("https:{s}")).ok()?
    } else {
        Url::parse(s).ok()?
    })
}
/// NetEase Cloud Music returns plain-HTTP CDN links although the CDN serves the same objects over
/// TLS. Reading them over HTTPS keeps ISP caches, captive portals and local ports that merely look
/// like proxies from answering for the CDN; the original link stays as a fallback.
pub(crate) fn secure_ncm_audio(url: &Url) -> Option<Url> {
    let host = url.host_str()?.trim_end_matches('.');
    let ncm = host == "music.126.net" || host.ends_with(".music.126.net");
    if url.scheme() != "http" || url.port().is_some() || !ncm {
        return None;
    }
    let mut secure = url.clone();
    secure.set_scheme("https").ok()?;
    Some(secure)
}
fn origin_hint(url: &Url) -> Option<&'static str> {
    let h = url.host_str()?.trim_end_matches('.');
    let belongs = |s: &str| h == s || h.strip_suffix(s).is_some_and(|p| p.ends_with('.'));
    if ["bilibili.com", "bilivideo.com", "bilivideo.cn", "hdslb.com"]
        .iter()
        .any(|s| belongs(s))
    {
        Some("https://www.bilibili.com/")
    } else if belongs("163.com") || belongs("126.net") {
        Some("https://music.163.com/")
    } else if belongs("qq.com") || belongs("gtimg.cn") {
        Some("https://y.qq.com/")
    } else if belongs("kugou.com") {
        Some("https://www.kugou.com/")
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Video,
    Audio,
    Image,
}
impl Kind {
    fn max(self) -> u64 {
        match self {
            Self::Video => 2 << 30,
            Self::Audio => 1 << 30,
            Self::Image => 25 << 20,
        }
    }
    fn accepts(self, ct: &str) -> bool {
        let s = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        s.is_empty()
            || matches!(
                s.as_str(),
                "application/octet-stream" | "binary/octet-stream"
            )
            || match self {
                Self::Video => s.starts_with("video/") || s == "application/mp4",
                Self::Audio => {
                    s.starts_with("audio/")
                        || matches!(
                            s.as_str(),
                            "video/mp4"
                                | "application/mp4"
                                | "application/ogg"
                                | "application/x-mpegurl"
                                | "application/vnd.apple.mpegurl"
                        )
                }
                Self::Image => s.starts_with("image/"),
            }
    }
}
struct ProviderAudioPlan { provider:crate::runtime::official_transport::Provider, candidates:Vec<Url>,cookie:String,agent:String }
#[derive(Clone)]
pub struct GrantedMedia {
    selfhost:Option<crate::runtime::selfhost::MediaPermit>,
    provider_audio: Option<std::sync::Arc<ProviderAudioPlan>>,
    url: Url,
    /// The provider's original plain-HTTP link, tried only when the upgraded `url` cannot be read.
    plain_fallback: Option<Url>,
    referer: Option<String>,
    kind: Kind,
    http: ProxyAwareHttpClient,
    last_access: std::sync::Arc<std::sync::Mutex<Instant>>,
}
impl fmt::Debug for GrantedMedia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrantedMedia")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
impl GrantedMedia {
    pub(crate) fn selfhost(http:&ProxyAwareHttpClient,url:Url,permit:crate::runtime::selfhost::MediaPermit)->Self{
        Self{selfhost:Some(permit),provider_audio:None,url,plain_fallback:None,referer:None,kind:Kind::Audio,http:http.clone(),last_access:std::sync::Arc::new(std::sync::Mutex::new(Instant::now()))}
    }
    /// Issue an audio capability to the host transport, not to plugin or UI code.
    pub(crate) fn song(http:&ProxyAwareHttpClient,source:&str,referer:Option<&str>)->Option<Self>{
        let url=parse(source)?;
        let (url,plain_fallback)=match secure_ncm_audio(&url){Some(secure)=>(secure,Some(url)),None=>(url,None)};
        Some(Self{selfhost:None,provider_audio:None,url,plain_fallback, kind:Kind::Audio, http:http.clone(),
            referer:referer.and_then(parse).map(|u|format!("{}/",u.origin().ascii_serialization())),
            last_access:std::sync::Arc::new(std::sync::Mutex::new(Instant::now()))})
    }
    pub(crate) fn official_audio(http:&ProxyAwareHttpClient,provider:crate::runtime::official_transport::Provider,urls:&[String],cookie:&str,agent:&str)->Option<Self>{
        if cookie.len()>8192 || agent.len()>512 || agent.is_empty() || cookie.bytes().chain(agent.bytes()).any(|b|b<32 || b>=127) {return None}
        // Prefer TLS. Only a provider that allows plain media keeps its original link as a fallback.
        let candidates=urls.iter().take(16).filter_map(|s|parse(s)).flat_map(|u|{
            let mut secure=u.clone();
            let upgraded=u.scheme()!="http" || secure.set_scheme("https").is_ok();
            let plain=(u.scheme()=="http").then_some(u);
            [upgraded.then_some(secure),plain]
        }).flatten().filter(|u|provider.media(u)).collect::<Vec<_>>();
        let mut grant=Self::song(http,candidates.first()?.as_str(),Some(provider.referer()))?;
        grant.provider_audio=Some(std::sync::Arc::new(ProviderAudioPlan{provider,candidates,cookie:cookie.into(),agent:agent.into()}));Some(grant)
    }
    fn touch(&self) -> Result<()> {
        let mut last = self.last_access.lock().unwrap_or_else(|e| e.into_inner());
        let minutes = match self.kind {
            Kind::Audio => 30,
            Kind::Video => 45,
            Kind::Image => 24 * 60,
        };
        if last.elapsed() >= Duration::from_secs(minutes * 60) {
            return Err(PluginError::Aborted("media grant expired".into()));
        }
        *last = Instant::now();
        Ok(())
    }
    pub async fn open(&self) -> io::Result<MediaReader> {
        if let Some(plan)=&self.provider_audio {
            let deadline=tokio::time::Instant::now()+Duration::from_secs(30);
            let mut error=None;
            for url in &plan.candidates {
                let remaining=deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero(){break}
                let mut g=self.clone();g.url=url.clone();
                match tokio::time::timeout(remaining.min(Duration::from_secs(15)),MediaReader::open(g)).await {
                    Ok(Ok(r))=>return Ok(r),Ok(Err(e))=>error=Some(e),Err(_)=>error=Some(io::Error::new(io::ErrorKind::TimedOut,"Audio CDN timed out"))
                }
            }
            return Err(error.unwrap_or_else(||io::Error::other("No approved audio CDN")))
        }
        let Some(plain)=self.plain_fallback.clone() else {return MediaReader::open(self.clone()).await};
        let secure=match MediaReader::open(self.clone()).await {Ok(r)=>return Ok(r),Err(e)=>e};
        tracing::debug!(status=?media_http_status(&secure),"secure audio CDN read failed, retrying provider link");
        let mut g=self.clone();g.url=plain;g.plain_fallback=None;
        // Keep the error that carries an HTTP status so callers can still tell an expired link apart.
        MediaReader::open(g).await.map_err(|plain|{
            if media_http_status(&secure).is_none() && media_http_status(&plain).is_some() {plain} else {secure}
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingCache {
    Provider,
    Off,
    PrepareAutoMix,
}

#[derive(Debug, Clone)]
pub enum RecordingSource{Remote{media:GrantedMedia,expires_at:Option<i64>},ManagedCache(std::path::PathBuf)}
#[derive(Debug, Clone)]
pub struct ProviderMovie {
    pub video: GrantedMedia,
    pub audio: Option<GrantedMedia>,
    pub cover: Option<GrantedMedia>,
    pub provider_id: String,
    pub quality: Option<String>,
    pub title: Option<String>,
    pub mv_id: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
}
/// Project only the getTrackMv contract; both the raw object and any headers die here.
pub(crate) fn protect(
    raw: &Value,
    fallback_id: &str,
    http: &ProxyAwareHttpClient,
) -> Option<ProviderMovie> {
    let referer = raw["referer"]
        .as_str()
        .and_then(parse)
        .map(|u| format!("{}/", u.origin().ascii_serialization()));
    let grant = |key: &str, kind| {
        Some(GrantedMedia {
            selfhost:None,provider_audio:None,
            url: parse(raw[key].as_str()?)?,
            plain_fallback: None,
            referer: referer.clone(),
            kind,
            http: http.clone(),
            last_access: std::sync::Arc::new(std::sync::Mutex::new(Instant::now())),
        })
    };
    let string = |key: &str, n| {
        let v: String = raw[key]
            .as_str()?
            .replace('\0', "")
            .trim()
            .chars()
            .take(n)
            .collect();
        (!v.is_empty()).then_some(v)
    };
    let dim = |key: &str| {
        let v = raw[key].as_f64()?.round();
        (1.0..=16384.).contains(&v).then_some(v as u32)
    };
    Some(ProviderMovie {
        video: grant("url", Kind::Video)?,
        audio: grant("audioUrl", Kind::Audio),
        cover: grant("coverUrl", Kind::Image),
        provider_id: string("providerId", 64)
            .unwrap_or_else(|| fallback_id.to_owned())
            .to_lowercase(),
        quality: string("quality", 32),
        title: string("title", 512),
        mv_id: string("mvId", 128).or_else(|| {
            raw["mvId"]
                .as_f64()
                .filter(|v| *v >= 1. && v.is_finite())
                .map(|n| format!("{}", n.trunc()))
        }),
        width: dim("width"),
        height: dim("height"),
        duration_seconds: raw["durationSeconds"]
            .as_f64()
            .filter(|s| *s > 0. && *s <= 86400.)
            .map(|v| (v * 1000.).round() / 1000.),
    })
}

#[cfg(test)]
#[path="mv_media_tests.rs"] mod tests;
