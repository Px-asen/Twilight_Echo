//! Credential-free cover grants share the public-address transport and CDN headers with the media player.
use super::{checked_url, origin_hint, parse};
use crate::{
    ProxyAwareHttpClient,
    error::{PluginError, Result},
};
use url::Url;

pub const MAX_IMAGE_BYTES: usize = 25 * 1024 * 1024;
pub struct ImageResponse {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub cacheable: bool,
}
pub fn cover_origin(raw: &str) -> Option<Url> {
    if raw.len() > 16_384 {
        return None;
    }
    let mut url = parse(raw)?;
    url.set_fragment(None);
    Some(url)
}
fn invalid(reason: &str) -> PluginError {
    PluginError::Network(format!("封面加载失败：{reason}"))
}
pub async fn fetch_cover(http: &ProxyAwareHttpClient, origin: &Url) -> Result<ImageResponse> {
    let mut url = checked_url(origin.clone()).ok_or_else(|| invalid("来源不可用"))?;
    if url
        .host_str()
        .is_some_and(|h| h.ends_with(".music.126.net"))
        && !url
            .query_pairs()
            .any(|(k, _)| k == "param" || k == "thumbnail")
    {
        url.query_pairs_mut().append_pair("param", "500y500");
    }
    for hops in 0..=5 {
        let mut headers=vec![("Accept".into(),"image/webp,image/png,image/jpeg,image/*;q=0.8".into()),("User-Agent".into(),"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36".into()),("Accept-Encoding".into(),"identity".into())];
        if let Some(r) = origin_hint(&url) {
            headers.push(("Referer".into(), r.into()));
        }
        let r = http
            .media_get(&url, &headers)
            .await
            .map_err(|_| invalid("连接失败"))?;
        if r.status().is_redirection() {
            let next = r
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| url.join(s).ok())
                .and_then(checked_url)
                .ok_or_else(|| invalid("重定向不可用"))?;
            if hops == 5 || (url.scheme() == "https" && next.scheme() != "https") {
                return Err(invalid("重定向不可用"));
            }
            url = next;
            continue;
        }
        if r.status() != reqwest::StatusCode::OK {
            return Err(invalid("音源未返回图片"));
        }
        return read_image_response(r).await;
    }
    Err(invalid("重定向过多"))
}

pub(crate) async fn read_image_response(mut r: reqwest::Response) -> Result<ImageResponse> {
    let mime = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !super::Kind::Image.accepts(&mime)
        || r.content_length()
            .is_some_and(|n| n > MAX_IMAGE_BYTES as u64)
    {
        return Err(invalid("图片格式或大小不受支持"));
    }
    let policy = r
        .headers()
        .get_all("cache-control")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','));
    let cacheable = !policy
        .map(|v| v.trim().to_ascii_lowercase().replace(' ', ""))
        .any(|v| {
            matches!(
                v.split('=').next().unwrap_or(""),
                "private" | "no-store" | "no-cache"
            ) || v == "max-age=0"
        })
        && !r.headers().contains_key("set-cookie")
        && !r
            .headers()
            .get("vary")
            .and_then(|s| s.to_str().ok())
            .is_some_and(|v| {
                v.split(',').any(|s| {
                    matches!(
                        s.trim().to_ascii_lowercase().as_str(),
                        "*" | "cookie" | "authorization"
                    )
                })
            });
    let mut bytes =
        Vec::with_capacity(r.content_length().unwrap_or(0).min(MAX_IMAGE_BYTES as u64) as usize);
    while let Some(part) = r.chunk().await.map_err(|_| invalid("读取中断"))? {
        if part.len() > MAX_IMAGE_BYTES - bytes.len() {
            return Err(invalid("图片过大"));
        }
        bytes.extend_from_slice(&part);
    }
    if bytes.is_empty() {
        return Err(invalid("图片为空"));
    }
    Ok(ImageResponse {
        bytes,
        mime,
        cacheable,
    })
}
