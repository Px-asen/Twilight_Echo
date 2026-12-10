//! Mirror the upstream audio response, not its credentials, cookies or location.
//! Preserve byte ranges and support HEAD without buffering the complete recording.
use super::{write_http_head, write_json_response};
use crate::BridgeResult;
use tokio::io::{AsyncWrite, AsyncWriteExt};
pub(super) async fn serve<W: AsyncWrite + Unpin>(
    stream: &mut W,
    client: &reqwest::Client,
    method: &str,
    url: &str,
    range: Option<&str>,
    fallback: &str,
    live: impl Fn() -> bool,
) -> BridgeResult<()> {
    let mut request = if method == "HEAD" {
        client.head(url)
    } else {
        client.get(url)
    }
    .header("user-agent", "TwilightEcho-CastProxy/1.0");
    if let Some(range) = range {
        request = request.header("range", range);
    }
    let Ok(mut response) = request.send().await else {
        return write_json_response(
            stream,
            502,
            &serde_json::json!({"error":"upstream_unavailable"}),
        )
        .await;
    };
    let status = response.status();
    if status.is_redirection() {
        return write_json_response(
            stream,
            502,
            &serde_json::json!({"error":"upstream_redirect_rejected"}),
        )
        .await;
    }
    if !status.is_success() && status.as_u16() != 416 {
        return write_json_response(
            stream,
            502,
            &serde_json::json!({"error":"upstream_http_error","status":status.as_u16()}),
        )
        .await;
    }
    if !live() {
        return write_json_response(
            stream,
            404,
            &serde_json::json!({"error":"media_token_invalid"}),
        )
        .await;
    }
    let h = response.headers();
    let content = h
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(fallback);
    let mut headers = vec![("cache-control", "no-store")];
    for k in ["content-range", "content-length", "accept-ranges"] {
        if let Some(v) = h.get(k).and_then(|v| v.to_str().ok()) {
            headers.push((k, v))
        }
    }
    write_http_head(stream, status.as_u16(), content, &headers).await?;
    if method != "HEAD" {
        while let Some(bytes) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            if !live() {
                break;
            }
            stream.write_all(&bytes).await?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    #[tokio::test]
    async fn direct_cast_preserves_partial_content_and_head_without_relaying_private_headers() {
        let sock = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        let upstream = tokio::spawn(async move {
            for expected in ["GET", "HEAD"] {
                let (mut s, _) = sock.accept().await.unwrap();
                let mut req = vec![];
                let mut buf = [0; 512];
                while !req.windows(4).any(|x| x == b"\r\n\r\n") {
                    let n = s.read(&mut buf).await.unwrap();
                    assert_ne!(n, 0);
                    req.extend_from_slice(&buf[..n]);
                }
                let raw = String::from_utf8(req).unwrap().to_ascii_lowercase();
                assert!(raw.starts_with(&format!(
                    "{} http://audio.example.invalid/song",
                    expected.to_lowercase()
                )));
                assert!(raw.contains("range: bytes=2-4"));
                let head=b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes 2-4/10\r\nAccept-Ranges: bytes\r\nContent-Length: 3\r\nSet-Cookie: probe=private\r\nLocation: /do-not-relay\r\nConnection: close\r\n\r\n";
                s.write_all(head).await.unwrap();
                if expected == "GET" {
                    s.write_all(b"234").await.unwrap();
                }
            }
        });
        let c = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(format!("http://{addr}")).unwrap())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        for method in ["GET", "HEAD"] {
            let mut bytes = vec![];
            serve(
                &mut bytes,
                &c,
                method,
                "http://audio.example.invalid/song",
                Some("bytes=2-4"),
                "audio/flac",
                || true,
            )
            .await
            .unwrap();
            let r = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
            let (head, body) = r.split_once("\r\n\r\n").unwrap();
            assert!(
                head.contains("206")
                    && head.contains("content-range: bytes 2-4/10")
                    && head.contains("content-length: 3")
            );
            assert!(!head.contains("cookie") && !head.contains("location"));
            assert_eq!(body, if method == "GET" { "234" } else { "" });
        }
        upstream.await.unwrap();
    }
}
