//! Transport only for the official URL strings constructed by the first-party platform reader.
//! Credentials stay on their requested platform; the HTTP client never follows redirects.
use crate::proxy::{ProxyAwareHttpClient, validate_remote_url};
use serde_json::{Value, json};
use std::time::Duration;
pub async fn read(http: &ProxyAwareHttpClient, q: &Value) -> std::result::Result<Value, String> {
    let url = validate_remote_url(q["url"].as_str().unwrap_or(""), false)
        .map_err(|_| "平台读取地址无效")?;
    let host = url.host_str().unwrap_or("");
    let path = url.path();
    let head = q["method"] == "HEAD";
    let allowed = match host {
        "163cn.tv" => head && q["redirect"] == "manual",
        "api.bilibili.com" => path == "/x/v3/fav/resource/list",
        "u.y.qq.com" => path == "/cgi-bin/musicu.fcg",
        "www.kuwo.cn" => path == "/api/www/playlist/playListInfo",
        "mobilecdn.kugou.com" => path == "/api/v3/special/song",
        "www.googleapis.com" => matches!(path, "/youtube/v3/playlistItems" | "/youtube/v3/videos"),
        "api.spotify.com" => path.starts_with("/v1/playlists/") && path.ends_with("/items"),
        "openapi.tidal.com" => {
            path.starts_with("/v2/playlists/") && path.ends_with("/relationships/items")
        }
        "api.deezer.com" => path.starts_with("/playlist/") && path.ends_with("/tracks"),
        "api.music.apple.com" => {
            path.starts_with("/v1/") && path.contains("/playlists/") && path.ends_with("/tracks")
        }
        _ => false,
    };
    if !allowed
        || url.port_or_known_default() != Some(443)
        || (!head && q["method"] != "GET")
        || head != (host == "163cn.tv")
    {
        return Err("平台读取地址或方法不受支持".into());
    }
    let mut headers = vec![];
    for (k, v) in q["headers"].as_object().into_iter().flatten() {
        let val = v.as_str().ok_or("无效的请求头")?;
        if val.len() > 16400 || val.contains(['\r', '\n']) {
            return Err("无效的请求头".into());
        }
        let ok = match k.to_ascii_lowercase().as_str() {
            "authorization" => {
                matches!(
                    host,
                    "api.spotify.com"
                        | "api.music.apple.com"
                        | "openapi.tidal.com"
                        | "www.googleapis.com"
                ) && val.starts_with("Bearer ")
            }
            "music-user-token" => host == "api.music.apple.com",
            "referer" => matches!(
                (host, val),
                ("api.bilibili.com", "https://www.bilibili.com/")
                    | ("u.y.qq.com", "https://y.qq.com/")
                    | ("www.kuwo.cn", "https://www.kuwo.cn/")
            ),
            _ => false,
        };
        if !ok {
            return Err("此平台不接受该授权信息".into());
        }
        headers.push((k.clone(), val.to_owned()));
    }
    let mut r = http
        .send_once(
            if head {
                reqwest::Method::HEAD
            } else {
                reqwest::Method::GET
            },
            &url,
            &headers,
            None,
            Some(Duration::from_secs(if head { 10 } else { 30 })),
        )
        .await
        .map_err(|_| "NETWORK: 平台读取失败，请检查网络或改用歌单文件导入")?;
    let status = r.status().as_u16();
    let location = r
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if r.status().is_redirection() && !head {
        return Err("平台返回了不受支持的重定向".into());
    }
    let mut bytes = Vec::new();
    if !head && r.status().is_success() {
        if r.content_length().is_some_and(|n| n > 8 * 1024 * 1024) {
            return Err("平台单页响应超过 8 MiB".into());
        }
        while let Some(b) = r.chunk().await.map_err(|_| "读取平台响应失败")? {
            if bytes.len() + b.len() > 8 * 1024 * 1024 {
                return Err("平台单页响应超过 8 MiB".into());
            }
            bytes.extend_from_slice(&b);
        }
    }
    let body = String::from_utf8(bytes).map_err(|_| "平台单页响应编码无效")?;
    Ok(json!({"status":status,"location":location,"body":body}))
}
