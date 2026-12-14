//! Seekable provider media. Request only the ranges needed by the audio or video decoder.
//! Servers returning 200 instead of 206 are spooled once to a delete-on-close file.
use super::{GrantedMedia, Kind, checked_url, origin_hint};
use reqwest::Response;
use std::{collections::VecDeque, io, io::SeekFrom};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::Mutex,
};

const PAGE: u64 = 256 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("{resource} server returned {status}")]
struct MediaStatus {
    resource: &'static str,
    status: u16,
}

/// Only an actual HTTP response qualifies, never validation or file I/O errors.
pub fn media_http_status(error: &io::Error) -> Option<u16> {
    Some(error.get_ref()?.downcast_ref::<MediaStatus>()?.status)
}

fn invalid(s: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn field<'a>(r: &'a Response, key: &str) -> Option<&'a str> {
    r.headers().get(key)?.to_str().ok()
}
fn validator(r: &Response) -> Option<String> {
    field(r, "etag")
        .filter(|s| s.starts_with('"'))
        .or_else(|| field(r, "last-modified"))
        .map(str::to_owned)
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
        validator: Option<String>,
    },
    Spool(Spool),
}
pub struct MediaReader {
    grant: GrantedMedia,
    len: u64,
    storage: Mutex<Storage>,
}
impl GrantedMedia {
    async fn request(&self, start: u64, end: u64, version: Option<&str>) -> io::Result<Response> {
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
                .media_get(&url, &headers)
                .await
                .map_err(|_| io::Error::other("media request failed"))?};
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
async fn page(mut r: Response, start: u64, end: u64, limit: u64) -> io::Result<(Page, u64)> {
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
        .map_err(|_| io::Error::other("failed to read media range"))?
    {
        if bytes.len() + c.len() > count {
            return Err(invalid("oversized media range"));
        }
        bytes.extend_from_slice(&c);
    }
    if bytes.len() != count {
        return Err(invalid("short media range"));
    }
    Ok((Page { start, bytes }, total))
}
impl MediaReader {
    pub(super) async fn open(grant: GrantedMedia) -> io::Result<Self> {
        grant.touch().map_err(io::Error::other)?;
        let response = grant.request(0, PAGE - 1, None).await?;
        let limit = grant.kind.max();
        let (len, store) = if response.status().as_u16() == 206 {
            let ver = validator(&response);
            let (first, len) = page(response, 0, PAGE - 1, limit).await?;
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
            storage: Mutex::new(store),
        })
    }
    pub fn byte_len(&self) -> u64 {
        self.len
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
                    let end = (offset + PAGE - 1).min(self.len - 1);
                    let r = self.grant.request(offset, end, version.as_deref()).await?;
                    if r.status().as_u16() != 206
                        || version.is_some()
                            && validator(&r)
                                .as_ref()
                                .is_some_and(|v| Some(v) != version.as_ref())
                    {
                        return Err(invalid("media representation changed during playback"));
                    }
                    let (p, len) = page(r, offset, end, self.grant.kind.max()).await?;
                    if len != self.len {
                        return Err(invalid("media size changed during playback"));
                    }
                    p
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
