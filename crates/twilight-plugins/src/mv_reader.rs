//! Seekable provider media. Request only the ranges needed by the audio or video decoder.
//! Servers returning 200 instead of 206 are spooled once to a delete-on-close file.
use super::{GrantedMedia, Kind, checked_url, origin_hint};
use crate::proxy::MediaRoute;
use reqwest::Response;
use std::{collections::VecDeque, io, io::SeekFrom};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::Mutex,
};

const PAGE: u64 = 256 * 1024;
/// QQ Music's CDN sends about 200 KB of each response at once and then about 200 KB per second.
/// A range beyond that burst always waits a full second, so stay well inside it.
const QQ_PAGE: u64 = 128 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("{resource} server returned {status}")]
struct MediaStatus {
    resource: &'static str,
    status: u16,
}

/// Only an actual HTTP response qualifies, never validation or file I/O errors.
pub fn media_http_status(error: &io::Error) -> Option<u16> {
    let cause = error.get_ref()?;
    if let Some(range) = cause.downcast_ref::<MediaRangeFailure>() {
        return media_http_status(&range.cause);
    }
    Some(cause.downcast_ref::<MediaStatus>()?.status)
}

/// Range coordinates and counts are safe to log; never retain the signed URL.
#[derive(Debug, thiserror::Error)]
#[error("{cause}")]
pub struct MediaRangeFailure {
    pub start: u64,
    pub end: u64,
    pub status: Option<u16>,
    pub received: usize,
    #[source]
    cause: io::Error,
}
impl MediaRangeFailure {
    pub fn from_io(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }

    pub fn retryable(&self) -> bool {
        matches!(self.status, Some(408 | 500 | 502 | 503 | 504))
            || matches!(
                self.cause.kind(),
                io::ErrorKind::ConnectionAborted | io::ErrorKind::UnexpectedEof | io::ErrorKind::TimedOut
            )
    }

    pub fn renewable(&self) -> bool {
        // A 200 on a later range or an inconsistent 206 is never fed to the
        // decoder. Only a new, independently verified grant can resume it.
        self.retryable() || matches!(self.status, Some(200 | 206 | 401 | 403 | 404 | 410))
    }
}

fn invalid(s: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn field<'a>(r: &'a Response, key: &str) -> Option<&'a str> {
    r.headers().get(key)?.to_str().ok()
}
fn strong_etag(value: &str) -> bool {
    value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .is_some_and(|s| s.bytes().all(|b| matches!(b, b'!' | b'#'..=b'~')))
}

fn http_date(value: &str) -> Option<chrono::NaiveDateTime> {
    const FORMAT: &str = "%a, %d %b %Y %H:%M:%S GMT";
    let date = chrono::NaiveDateTime::parse_from_str(value, FORMAT).ok()?;
    (date.format(FORMAT).to_string() == value).then_some(date)
}

struct RangeValidator {
    value: String,
    send_if_range: bool,
}
impl RangeValidator {
    fn response_value(r: &Response) -> Option<&str> {
        field(r, "etag")
            .filter(|v| strong_etag(v))
            .or_else(|| field(r, "last-modified"))
    }

    fn from_response(r: &Response) -> Option<Self> {
        let value = Self::response_value(r)?;
        // Some NCM CDNs return a local-time Last-Modified but answer 200 if
        // it is echoed in If-Range. Keep it for comparison, not as a condition.
        let send_if_range = match field(r, "etag") {
            Some(tag) => strong_etag(tag),
            None => http_date(value)
                .zip(field(r, "date").and_then(http_date))
                .is_some_and(|(modified, date)| date - modified >= chrono::Duration::seconds(60)),
        };
        Some(Self {
            value: value.into(),
            send_if_range,
        })
    }
}
struct Page {
    start: u64,
    bytes: Vec<u8>,
}
struct Spool {
    file: File,
    received: u64,
    response: Option<Response>,
    length: Option<u64>,
    limit: u64,
}
impl Spool {
    async fn fill(&mut self, until: Option<u64>) -> io::Result<()> {
        while until.is_none_or(|target| self.received < target) {
            let Some(response) = &mut self.response else {
                break;
            };
            let chunk = response
                .chunk()
                .await
                .map_err(|_| io::Error::other("media download interrupted"))?;
            let Some(chunk) = chunk else {
                self.response = None;
                if self.length.is_some_and(|len| len != self.received) {
                    return Err(invalid("truncated media response"));
                }
                break;
            };
            let end = self.received + chunk.len() as u64;
            if end > self.limit || self.length.is_some_and(|len| end > len) {
                return Err(invalid("media response exceeds limit"));
            }
            self.file.seek(SeekFrom::Start(self.received)).await?;
            self.file.write_all(&chunk).await?;
            self.received = end;
            if self.length == Some(end) {
                self.response = None;
            }
        }
        Ok(())
    }
}
enum Storage {
    Ranges {
        pages: VecDeque<Page>,
        validator: Option<RangeValidator>,
    },
    Spool(Spool),
}
pub struct MediaReader {
    grant: GrantedMedia,
    len: u64,
    range_timeout: Option<std::time::Duration>,
    storage: Mutex<Storage>,
}
impl GrantedMedia {
    fn page_size(&self) -> u64 {
        match &self.provider_audio {
            Some(plan) if plan.provider == crate::runtime::official_transport::Provider::QqMusic => QQ_PAGE,
            _ => PAGE,
        }
    }

    /// Check availability without returning headers or media bytes to the plugin.
    pub(crate) async fn probe_status(&self) -> io::Result<reqwest::StatusCode> {
        self.request(0, 0, None).await.map(|response| response.status())
    }

    async fn request(&self, start: u64, end: u64, version: Option<&str>) -> io::Result<Response> {
        let mut route = MediaRoute::Auto;
        let result = self.request_via(start, end, version, &mut route).await;
        if result.is_err() && route == MediaRoute::UsedProbe {
            return self
                .request_via(start, end, version, &mut MediaRoute::SkipProbe)
                .await;
        }
        result
    }

    async fn request_via(
        &self,
        start: u64,
        end: u64,
        version: Option<&str>,
        route: &mut MediaRoute,
    ) -> io::Result<Response> {
        let mut url = self.url.clone();
        for hop in 0..=5 {
            let mut headers=vec![
                ("Range".into(),format!("bytes={start}-{end}")),("Accept-Encoding".into(),"identity".into()),
                ("User-Agent".into(),"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36".into()),
                ("Accept-Language".into(),"zh-CN,zh;q=0.9,en;q=0.8".into()),("Accept".into(),"*/*".into())];
            if let Some(v) = origin_hint(&url).or(self.referer.as_deref()) {
                headers.push(("Referer".into(), v.into()));
            }
            if let Some(v) = version {
                headers.push(("If-Range".into(), v.into()));
            }
            if let Some(auth)=&self.provider_audio {
                if !auth.provider.media(&url) {return Err(invalid("Media redirect outside provider grant"))}
                if let Some(ua)=headers.iter_mut().find(|(k,_)|k=="User-Agent"){ua.1=auth.agent.clone()}
                if url.origin()==self.url.origin() && auth.provider.credentials(&url) && !auth.cookie.is_empty() {
                    headers.push(("Cookie".into(),auth.cookie.clone()));
                }
            }
            let response=if let Some(permit)=&self.selfhost{
                permit.check(&url).map_err(|_|invalid("自建服务器媒体授权已失效"))?;
                let r=self.http.send_once(reqwest::Method::GET,&url,&headers,None,Some(std::time::Duration::from_secs(25))).await.map_err(|_|invalid("自建服务器媒体读取失败"))?;
                if r.status().is_redirection(){return Err(invalid("自建服务器不允许媒体跳转"))}
                permit.check(&url).map_err(|_|invalid("自建服务器媒体授权已失效"))?;r
            }else{self
                .http
                .media_get(&url, &headers, route)
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::ConnectionAborted, "media request failed"))?};
            if !response.status().is_redirection() {
                if !matches!(response.status().as_u16(), 200 | 206) {
                    return Err(io::Error::other(MediaStatus {
                        resource: match self.kind {
                            Kind::Audio => "Audio",
                            Kind::Video => "MV",
                            Kind::Image => "Image",
                        },
                        status: response.status().as_u16(),
                    }));
                }
                if !self
                    .kind
                    .accepts(field(&response, "content-type").unwrap_or(""))
                {
                    return Err(invalid("unexpected media content type"));
                }
                if field(&response, "content-encoding")
                    .is_some_and(|v| !v.eq_ignore_ascii_case("identity"))
                {
                    return Err(invalid("content encoding does not preserve media offsets"));
                }
                return Ok(response);
            }
            if hop == 5 {
                return Err(invalid("too many media redirects"));
            }
            let next = field(&response, "location")
                .and_then(|v| url.join(v).ok())
                .and_then(checked_url)
                .ok_or_else(|| invalid("unauthorized media redirect"))?;
            if url.scheme() == "https" && next.scheme() != "https" {
                return Err(invalid("insecure media redirect"));
            }
            url = next;
        }
        Err(invalid("too many media redirects"))
    }
}
async fn page(
    mut r: Response,
    start: u64,
    end: u64,
    limit: u64,
    received: &mut usize,
) -> io::Result<(Page, u64)> {
    let range = field(&r, "content-range")
        .and_then(|v| v.strip_prefix("bytes "))
        .and_then(|v| v.split_once('/'))
        .and_then(|(s, t)| {
            let (a, b) = s.split_once('-')?;
            Some((
                a.parse::<u64>().ok()?,
                b.parse::<u64>().ok()?,
                t.parse::<u64>().ok()?,
            ))
        });
    let (a, b, total) = range.ok_or_else(|| invalid("invalid media byte range"))?;
    if a != start || b < a || b > end || total <= b || total > limit {
        return Err(invalid("inconsistent media byte range"));
    }
    let count = (b - a + 1) as usize;
    if r.content_length().is_some_and(|n| n != count as u64) {
        return Err(invalid("invalid media range length"));
    }
    let mut bytes = Vec::with_capacity(count);
    while let Some(c) = r
        .chunk()
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::UnexpectedEof, "failed to read media range"))?
    {
        *received += c.len();
        if bytes.len() + c.len() > count {
            return Err(invalid("oversized media range"));
        }
        bytes.extend_from_slice(&c);
    }
    if bytes.len() != count {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short media range"));
    }
    Ok((Page { start, bytes }, total))
}
impl MediaReader {
    pub(super) async fn open(grant: GrantedMedia) -> io::Result<Self> {
        grant.touch().map_err(io::Error::other)?;
        let first_end = grant.page_size() - 1;
        let response = grant.request(0, first_end, None).await?;
        let limit = grant.kind.max();
        let (len, store) = if response.status().as_u16() == 206 {
            let ver = RangeValidator::from_response(&response);
            let mut received = 0;
            let (first, len) = page(response, 0, first_end, limit, &mut received).await?;
            (
                len,
                Storage::Ranges {
                    pages: VecDeque::from([first]),
                    validator: ver,
                },
            )
        } else {
            let length = response.content_length();
            if length.is_some_and(|n| n == 0 || n > limit) {
                return Err(invalid("invalid media length"));
            }
            let mut spool = Spool {
                response: Some(response),
                received: 0,
                file: File::from_std(tempfile::tempfile()?),
                length,
                limit,
            };
            let len = if let Some(len) = length {
                len
            } else {
                spool.fill(None).await?;
                spool.received
            };
            if len == 0 {
                return Err(invalid("empty media response"));
            }
            (len, Storage::Spool(spool))
        };
        Ok(Self {
            grant,
            len,
            range_timeout: None,
            storage: Mutex::new(store),
        })
    }
    pub fn byte_len(&self) -> u64 {
        self.len
    }

    pub fn with_range_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.range_timeout = Some(timeout);
        self
    }

    /// A refreshed URL may select a different encoding. Check the cached page
    /// adjacent to the gap (or the last page read before a seek) before reuse.
    pub async fn verify_resume(&self, old: &Self, offset: u64) -> io::Result<()> {
        if self.len != old.len {
            return Err(invalid("renewed media size changed"));
        }
        let (start, bytes, version) = {
            let storage = old.storage.lock().await;
            let Storage::Ranges { pages, validator } = &*storage else {
                return Err(invalid("no media range to verify"));
            };
            let anchor = pages.iter()
                .find(|p| p.start + p.bytes.len() as u64 == offset)
                .or_else(|| pages.back())
                .ok_or_else(|| invalid("no media range to verify"))?;
            (
                anchor.start,
                anchor.bytes.clone(),
                validator.as_ref().map(|v| v.value.clone()),
            )
        };
        if let Some(tag) = version.as_deref() {
            let storage = self.storage.lock().await;
            if !matches!(&*storage, Storage::Ranges { validator: Some(v), .. } if v.value == tag) {
                return Err(invalid("renewed media validator changed"));
            }
        }
        let mut check = vec![0; bytes.len()];
        let n = self.read_at(start, &mut check).await?;
        if n != bytes.len() || check != bytes {
            return Err(invalid("renewed media bytes changed"));
        }
        Ok(())
    }

    async fn fetch_page(&self, start: u64, version: Option<&RangeValidator>) -> io::Result<Page> {
        let end = (start + self.grant.page_size() - 1).min(self.len - 1);
        let mut status = None;
        let mut received = 0;
        let fetch = async {
            let condition = version.filter(|v| v.send_if_range).map(|v| v.value.as_str());
            let r = self.grant.request(start, end, condition).await?;
            status = Some(r.status().as_u16());
            if status != Some(206)
                || version
                    .zip(RangeValidator::response_value(&r))
                    .is_some_and(|(old, new)| old.value != new)
            {
                return Err(invalid("media representation changed during playback"));
            }
            let (p, len) = page(r, start, end, self.grant.kind.max(), &mut received).await?;
            if len != self.len {
                return Err(invalid("media size changed during playback"));
            }
            Ok(p)
        };
        let result = match self.range_timeout {
            Some(limit) => tokio::time::timeout(limit, fetch).await.unwrap_or_else(|_| {
                Err(io::Error::new(io::ErrorKind::TimedOut, "media range timed out"))
            }),
            None => fetch.await,
        };
        result.map_err(|cause| {
            let failure = MediaRangeFailure {
                start,
                end,
                status: status.or_else(|| media_http_status(&cause)),
                received,
                cause,
            };
            io::Error::new(failure.cause.kind(), failure)
        })
    }
    pub async fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        if let Some(p)=&self.grant.selfhost{p.check(&self.grant.url).map_err(|_|invalid("自建服务器媒体授权已失效"))?;}
        self.grant.touch().map_err(io::Error::other)?;
        let n = (out.len() as u64).min(self.len.saturating_sub(offset)) as usize;
        if n == 0 {
            return Ok(0);
        }
        let mut store = self.storage.lock().await;
        let take= match &mut *store {
            Storage::Spool(s) => {
                s.fill(Some(offset + n as u64)).await?;
                s.file.seek(SeekFrom::Start(offset)).await?;
                s.file.read_exact(&mut out[..n]).await?;
                n
            }
            Storage::Ranges {
                pages,
                validator: version,
            } => {
                let idx = pages
                    .iter()
                    .position(|p| offset >= p.start && offset - p.start < p.bytes.len() as u64);
                let target = if let Some(index) = idx {
                    pages.remove(index).unwrap()
                } else {
                    self.fetch_page(offset, version.as_ref()).await?
                };
                let i = (offset - target.start) as usize;
                let take = n.min(target.bytes.len() - i);
                out[..take].copy_from_slice(&target.bytes[i..i + take]);
                pages.push_back(target);
                if pages.len() > 4 {
                    pages.pop_front();
                }
                take
            }
        };
        if let Some(p)=&self.grant.selfhost{if p.check(&self.grant.url).is_err(){out[..take].fill(0);return Err(invalid("自建服务器媒体授权已失效"));}}
        Ok(take)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{proxy::ProxyAwareHttpClient, runtime::official_transport::Provider};

    #[test]
    fn qq_audio_ranges_stay_inside_the_cdn_burst() {
        let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
        let qq = GrantedMedia::official_audio(
            &http, Provider::QqMusic, &["https://dl.stream.qqmusic.qq.com/a.flac".into()], "", "test",
        ).unwrap();
        assert!(qq.page_size() < 190 * 1024);
        let other = GrantedMedia::song(&http, "https://m701.music.126.net/a.flac", None).unwrap();
        assert_eq!(other.page_size(), PAGE);
    }
}
