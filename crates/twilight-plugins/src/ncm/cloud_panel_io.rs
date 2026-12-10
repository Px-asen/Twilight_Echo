//! Byte transport for account-bound cloud jobs. The provider sees metadata, never paths.
//! Bodies are streamed once: in particular a failed NOS POST is never replayed via a second proxy.
use crate::{
    PluginError, Result,
    ncm::gateway::PureRustNcmGateway,
    proxy::{is_loopback_host, read_response_bounded},
};
use futures::stream;
use md5::{Digest, Md5};
use reqwest::{Client, Response, redirect::Policy};
use std::{path::Path, sync::Arc, time::Duration};
use tempfile::NamedTempFile;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use url::Url;
pub type Progress = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

pub async fn hash_selected(
    path: &Path,
    size: u64,
    progress: Progress,
) -> Result<(String, tokio::fs::File)> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut digest = Md5::new();
    let mut bytes = 0;
    let mut block = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut block).await?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > size {
            return Err(PluginError::InvalidInput("文件已变化，请重新选择".into()));
        }
        digest.update(&block[..n]);
        progress(bytes, Some(size));
    }
    if bytes != size {
        return Err(PluginError::InvalidInput("文件已变化，请重新选择".into()));
    }
    file.rewind().await?;
    Ok((format!("{:x}", digest.finalize()), file))
}
fn url(g: &PureRustNcmGateway, u: Url) -> Result<Url> {
    if g.config().allow_loopback_http
        && u.scheme() == "http"
        && u.host_str().is_some_and(is_loopback_host)
        && u.username().is_empty()
        && u.password().is_none()
    {
        return Ok(u);
    }
    crate::mv_media::checked_url(u)
        .ok_or_else(|| PluginError::Security("无效的云盘存储地址".into()))
}
async fn client(g: &PureRustNcmGateway, u: &Url) -> Result<Client> {
    let mut c = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45));
    if let Some(p) = g.http_client().resolve_proxy_for_url(u).await {
        c = c.proxy(
            reqwest::Proxy::all(p).map_err(|_| PluginError::Network("云盘代理配置无效".into()))?,
        );
    } else if !g.config().allow_loopback_http {
        c = c.dns_resolver(Arc::new(crate::mv_media::MediaDns));
    }
    c.build()
        .map_err(|_| PluginError::Network("无法连接云盘存储服务".into()))
}
fn parsed(g: &PureRustNcmGateway, raw: &str) -> Result<Url> {
    url(
        g,
        Url::parse(raw).map_err(|_| PluginError::InvalidInput("云盘传输地址无效".into()))?,
    )
}
pub struct UploadBody<'a> {
    pub url: &'a str,
    pub token: &'a str,
    pub md5: &'a str,
    pub ext: &'a str,
    pub size: u64,
}
pub async fn send(
    g: &PureRustNcmGateway,
    file: tokio::fs::File,
    body: UploadBody<'_>,
    on_progress: Progress,
) -> Result<()> {
    let dest = parsed(g, body.url)?;
    let dest_client = client(g, &dest).await?;
    let mime = match body.ext {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" | "wave" => "audio/wav",
        "aac" => "audio/aac",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "aiff" | "aif" => "audio/aiff",
        _ => "application/octet-stream",
    };
    let size = body.size;
    let expected = body.md5.to_string();
    let verified = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let end = verified.clone();
    let chunks = stream::try_unfold(
        (file, 0u64, Md5::new()),
        move |(mut f, mut n, mut digest)| {
            let progress = on_progress.clone();
            let expected = expected.clone();
            let end = end.clone();
            async move {
                if n == size {
                    return Ok(None);
                }
                let mut b = vec![0u8; (size - n).min(128 * 1024) as usize];
                let read = f.read(&mut b).await?;
                b.truncate(read);
                n += read as u64;
                if read == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "文件已变化，请重新选择",
                    ));
                }
                digest.update(&b);
                if n == size {
                    if format!("{:x}", digest.clone().finalize()) != expected
                        || f.metadata().await?.len() != size
                    {
                        return Err(std::io::Error::other("文件已变化，请重新选择"));
                    }
                    end.store(true, std::sync::atomic::Ordering::Release);
                }
                progress(n, Some(size));
                Ok(Some((b, (f, n, digest))))
            }
        },
    );
    let r = dest_client
        .post(dest)
        .header("x-nos-token", body.token)
        .header("Content-MD5", body.md5)
        .header("Content-Type", mime)
        .header("Content-Length", size)
        .body(reqwest::Body::wrap_stream(chunks))
        .send()
        .await
        .map_err(|_| PluginError::Network("云盘上传未成功，请检查文件和网络".into()))?;
    let status = r.status();
    let _ = read_response_bounded(r, 8192).await?;
    if !status.is_success() || !verified.load(std::sync::atomic::Ordering::Acquire) {
        return Err(PluginError::Network(format!(
            "云盘存储未确认完整上传（HTTP {}）",
            status.as_u16()
        )));
    }
    Ok(())
}
async fn get(g: &PureRustNcmGateway, raw: &str) -> Result<Response> {
    let mut dest = parsed(g, raw)?;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..=5 {
        if !seen.insert(dest.clone()) {
            break;
        }
        let r = client(g, &dest)
            .await?
            .get(dest.clone())
            .send()
            .await
            .map_err(|_| PluginError::Network("云盘下载连接失败".into()))?;
        if r.status().is_success() {
            return Ok(r);
        }
        if !matches!(r.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(PluginError::Network(format!(
                "下载服务器返回 HTTP {}",
                r.status().as_u16()
            )));
        }
        let next = r
            .headers()
            .get("location")
            .and_then(|l| l.to_str().ok())
            .and_then(|s| dest.join(s).ok())
            .ok_or_else(|| PluginError::Network("云盘下载重定向无效".into()))?;
        if dest.scheme() == "https" && next.scheme() != "https" {
            return Err(PluginError::Security("下载重定向不允许 HTTPS 降级".into()));
        }
        dest = url(g, next)?;
    }
    Err(PluginError::Network("云盘下载重定向过多或形成循环".into()))
}
pub async fn download(
    g: &PureRustNcmGateway,
    raw: &str,
    dir: &Path,
    progress: Progress,
) -> Result<(NamedTempFile, u64)> {
    let mut response = get(g, raw).await?;
    let total = response.content_length().filter(|&n| n > 0);
    let staged = tempfile::Builder::new()
        .prefix(".twilight-cloud-")
        .tempfile_in(dir)?;
    let mut out = tokio::fs::File::from_std(staged.reopen()?);
    let mut n = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| PluginError::Network("云盘下载中断".into()))?
    {
        out.write_all(&chunk).await?;
        n += chunk.len() as u64;
        progress(n, total);
    }
    if n == 0 || total.is_some_and(|s| s != n) {
        return Err(PluginError::Network("下载文件不完整".into()));
    }
    out.flush().await?;
    out.sync_all().await?;
    drop(out);
    Ok((staged, n))
}
