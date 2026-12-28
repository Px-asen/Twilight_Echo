use super::*;
use crate::proxy::{ProxyConfig, ProxyMode};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
type Reply = Arc<dyn Fn(&str) -> Vec<u8> + Send + Sync>;
async fn fixture(
    reply: Reply,
) -> (
    ProxyAwareHttpClient,
    Arc<Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    let (addr, requests, task) = serve(reply).await;
    let config = ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some(format!("http://{addr}")),
        no_proxy: Some("localhost".into()),
        ..Default::default()
    };
    (ProxyAwareHttpClient::new(config).unwrap(), requests, task)
}

async fn serve(
    reply: Reply,
) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let reply = reply.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut block = [0; 2048];
                while !raw.windows(4).any(|v| v == b"\r\n\r\n") {
                    let n = socket.read(&mut block).await.unwrap_or(0);
                    if n == 0 || raw.len() > 32768 {
                        return;
                    }
                    raw.extend_from_slice(&block[..n]);
                }
                let header = String::from_utf8(raw).unwrap().to_ascii_lowercase();
                log.lock().unwrap().push(header.clone());
                let _ = socket.write_all(&reply(&header)).await;
            });
        }
    });
    (addr, requests, task)
}
fn response(status: &str, headers: &str, data: &[u8]) -> Vec<u8> {
    let mut r = format!("HTTP/1.1 {status}\r\nConnection: close\r\n{headers}\r\n").into_bytes();
    r.extend_from_slice(data);
    r
}
fn probed_client(proxy: std::net::SocketAddr, cdn: std::net::SocketAddr) -> ProxyAwareHttpClient {
    ProxyAwareHttpClient::new(ProxyConfig {
        probe_ports: vec![proxy.port()],
        no_proxy: Some(String::new()),
        ..Default::default()
    }).unwrap().with_test_cdn(cdn)
}

#[tokio::test]
async fn probed_proxy_keeps_lookup_json_and_valid_cdn_redirects() {
    let (proxy, via, server) = serve(Arc::new(|h| {
        if h.starts_with("get http://cdn.invalid/oversize ") {
            response("200 OK", "Content-Type: image/jpeg\r\nContent-Length: 26214401\r\n", &[])
        } else if h.starts_with("get http://cdn.invalid/query ") {
            response("200 OK", "Content-Type: application/json; charset=utf-8\r\n", b"{}")
        } else if h.starts_with("get http://cdn.invalid/image ") {
            response("200 OK", "Content-Type: image/jpeg\r\n", b"image")
        } else {
            response("302 Found", "Location: /image\r\n", &[])
        }
    })).await;
    let (cdn, direct, origin) = serve(Arc::new(|_| response("403 Forbidden", "", &[]))).await;
    let http = probed_client(proxy, cdn);
    let lookup = Url::parse("http://cdn.invalid/query").unwrap();
    let reply = http.media_get(&lookup, &[], &mut crate::proxy::MediaRoute::Auto).await.unwrap();
    assert_eq!(reply.json::<Value>().await.unwrap(), json!({}));
    let url = cover::cover_origin("http://cdn.invalid/cover").unwrap();
    assert_eq!(cover::fetch_cover(&http, &url).await.unwrap().bytes, b"image");
    let large = cover::cover_origin("http://cdn.invalid/oversize").unwrap();
    assert!(cover::fetch_cover(&http, &large).await.is_err());
    assert_eq!(via.lock().unwrap().len(), 4);
    assert!(direct.lock().unwrap().is_empty());
    server.abort();
    origin.abort();
}

#[tokio::test]
async fn bad_probe_retries_original_cover_once_and_respects_custom_proxy() {
    let reply: Reply = Arc::new(|h| {
        if h.contains("/private ") {
            response("302 Found", "Location: http://127.0.0.1/private\r\n", &[])
        } else if h.contains("/redirect ") {
            response("302 Found", "Location: /login\r\n", &[])
        } else {
            response("200 OK", "Content-Type: text/html\r\n", b"login")
        }
    });
    let (proxy, via, server) = serve(reply.clone()).await;
    let (cdn, direct, origin) = serve(Arc::new(|_| {
        response("200 OK", "Content-Type: image/jpeg\r\n", b"cover")
    })).await;
    let http = probed_client(proxy, cdn);
    for path in ["private", "redirect", "html"] {
        let url = cover::cover_origin(&format!("http://cdn.invalid/{path}")).unwrap();
        assert_eq!(cover::fetch_cover(&http, &url).await.unwrap().bytes, b"cover");
        assert!(direct.lock().unwrap().last().unwrap().starts_with(&format!("get /{path} ")));
    }
    assert_eq!(via.lock().unwrap().len(), 4);
    let (configured, log, custom) = fixture(reply).await;
    let url = cover::cover_origin("http://cdn.invalid/html").unwrap();
    assert!(cover::fetch_cover(&configured.with_test_cdn(cdn), &url).await.is_err());
    assert_eq!(log.lock().unwrap().len(), 1);
    assert_eq!(direct.lock().unwrap().len(), 3);
    custom.abort();
    server.abort();
    origin.abort();
}

#[tokio::test]
async fn probed_json_instead_of_audio_retries_the_same_range() {
    let (proxy, via, server) = serve(Arc::new(|_| {
        response("200 OK", "Content-Type: application/json\r\n", b"{}")
    })).await;
    let (cdn, direct, origin) = serve(Arc::new(|_| {
        response("206 Partial Content", "Content-Type: audio/mpeg\r\nContent-Range: bytes 0-0/2\r\nContent-Length: 1\r\n", &[0])
    })).await;
    let http = probed_client(proxy, cdn);
    let song = GrantedMedia::song(&http, "http://cdn.invalid/song", None).unwrap();
    assert_eq!(song.probe_status().await.unwrap(), 206);
    for requests in [via, direct] {
        let log = requests.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(log[0].contains("range: bytes=0-0"));
    }
    server.abort();
    origin.abort();
}

#[test]
fn result_is_a_typed_capability_not_a_provider_address() {
    let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
    for bad in [
        "file:///D:/movie.mp4",
        "data:video/mp4,ABC",
        "https://user:pass@cdn.example/path",
        "http://127.0.0.1/",
        "http://[::ffff:192.168.1.1]/",
    ] {
        assert!(protect(&json!({"url":bad}), "fixture", &http).is_none());
    }
    let movie=protect(&json!({"url":"//cdn.example/movie.mp4?sig=must-not-appear","audioUrl":"file:///not-a-grant","referer":"https://source.example/private?q=hidden","width":640,"height":20500,"durationSeconds":8.03456,"mvId":12,"title":"  Night\0 film  "}),"FiXtUrE",&http).unwrap();
    assert_eq!(movie.provider_id, "fixture");
    assert_eq!(movie.width, Some(640));
    assert_eq!(movie.height, None);
    assert_eq!(movie.duration_seconds, Some(8.035));
    assert_eq!(movie.title.as_deref(), Some("Night film"));
    assert!(movie.audio.is_none());
    assert!(!format!("{movie:?}").contains("cdn.example"));
    assert_eq!(
        movie.video.referer.as_deref(),
        Some("https://source.example/")
    );
}
#[tokio::test]
async fn reads_exact_ranges_and_refreshes_cdns_referer_on_redirect() {
    let total = 650_000usize;
    let (http,log,server)=fixture(Arc::new(move|h|{
        if h.starts_with("get http://movie.example/start "){return response("302 Found","Location: http://film.bilivideo.com/asset\r\nContent-Length: 0\r\n",&[])}
        let v=h.lines().find_map(|s|s.strip_prefix("range: bytes=")).unwrap();
        let (a,b)=v.split_once('-').unwrap();let a=a.parse::<usize>().unwrap();let b=b.parse::<usize>().unwrap().min(total-1);
        let bytes=(a..=b).map(|v|(v%251)as u8).collect::<Vec<_>>();
        response("206 Partial Content",&format!("Content-Type: video/mp4\r\nContent-Range: bytes {a}-{b}/{total}\r\nContent-Length: {}\r\nETag: \"one\"\r\n",bytes.len()),&bytes)
    })).await;
    let g=protect(&json!({"url":"http://movie.example/start","referer":"https://origin.example/private?q=hidden"}),"test",&http).unwrap();
    let r = g.video.open().await.unwrap();
    assert_eq!(r.byte_len(), total as u64);
    let mut bytes = [0; 11];
    for pos in [32, 524300, 12, 524320] {
        assert_eq!(r.read_at(pos, &mut bytes).await.unwrap(), bytes.len());
        for (i, x) in bytes.iter().enumerate() {
            assert_eq!(*x, ((pos as usize + i) % 251) as u8)
        }
    }
    let used = log.lock().unwrap();
    assert_eq!(
        used.len(),
        4,
        "two range reads (two redirects), cached repeats reused"
    );
    assert!(used[0].contains("referer: https://origin.example/"));
    assert!(used[1].contains("referer: https://www.bilibili.com/"));
    assert!(used[2].contains("if-range: \"one\""));
    assert!(
        used.iter()
            .all(|s| !s.contains("cookie:") && !s.contains("hidden"))
    );
    server.abort();
}
#[tokio::test]
async fn only_strong_validators_are_sent_in_if_range() {
    let gmt = "Sun, 06 Nov 1994 08:49:37 GMT";
    for (modified, etag, expected) in [
        (gmt, "", Some("sun, 06 nov 1994 08:49:37 gmt")),
        (gmt, "ETag: W/\"one\"\r\n", None),
        (gmt, "ETag: \"unclosed\r\n", None),
        ("Sun, 06 Nov 1994 16:49:37 +0800", "", None),
        ("Sun, 06 Nov 1994 16:49:37 CST", "ETag: \"one\"\r\n", Some("\"one\"")),
        ("Sun, 06 Nov 1994 08:50:36 GMT", "", None),
        ("Sun, 31 Nov 1994 08:49:37 GMT", "", None),
    ] {
        let (http, log, server) = fixture(Arc::new(move |h| {
            let start = usize::from(h.contains("range: bytes=1-1"));
            response(
                "206 Partial Content",
                &format!("Content-Range: bytes {start}-{start}/2\r\nContent-Length: 1\r\n{etag}Last-Modified: {modified}\r\nDate: Sun, 06 Nov 1994 08:50:37 GMT\r\n"),
                &[start as u8],
            )
        })).await;
        let grant = GrantedMedia::song(&http, "http://cdn.example/song", None).unwrap();
        let reader = grant.open().await.unwrap();
        let mut byte = [0];
        assert_eq!(reader.read_at(1, &mut byte).await.unwrap(), 1);
        assert_eq!(byte, [1]);
        let requests = log.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let condition = requests[1].lines().find_map(|s| s.strip_prefix("if-range: "));
        assert_eq!(condition, expected, "{modified} {etag}");
        server.abort();
    }
}

#[tokio::test]
async fn rejects_changed_ranges_even_without_a_usable_if_range() {
    for status in [200, 206] {
        let (http, log, server) = fixture(Arc::new(move |h| {
            if h.contains("range: bytes=0-") {
                return response("206 Partial Content", "Content-Range: bytes 0-0/2\r\nLast-Modified: Sun, 06 Nov 1994 16:49:37 +0800\r\n", b"A");
            }
            if status == 200 {
                return response("200 OK", "Content-Length: 2\r\n", b"AB");
            }
            response("206 Partial Content", "Content-Range: bytes 1-1/2\r\nLast-Modified: Sun, 06 Nov 1994 17:49:37 +0800\r\n", b"X")
        })).await;
        let grant = GrantedMedia::song(&http, "http://cdn.example/song", None).unwrap();
        let reader = grant.open().await.unwrap();
        let mut out = [0];
        let error = reader.read_at(1, &mut out).await.unwrap_err();
        let failure = MediaRangeFailure::from_io(&error).unwrap();
        assert_eq!((failure.status, failure.received), (Some(status), 0));
        assert_eq!(out, [0]);
        assert_eq!(log.lock().unwrap().len(), 2);
        server.abort();
    }
}

#[tokio::test]
async fn unknown_length_sequential_media_spools_once_and_can_seek_back() {
    let (http, log, server) = fixture(Arc::new(|_| {
        response("200 OK", "Content-Type: video/mp4\r\n", b"ABCDEFGHIJKL")
    }))
    .await;
    let r = protect(&json!({"url":"http://movie.example/film"}), "test", &http)
        .unwrap()
        .video
        .open()
        .await
        .unwrap();
    let mut buf = [0; 4];
    assert_eq!(r.byte_len(), 12);
    r.read_at(7, &mut buf).await.unwrap();
    assert_eq!(&buf, b"HIJK");
    r.read_at(1, &mut buf).await.unwrap();
    assert_eq!(&buf, b"BCDE");
    assert_eq!(r.read_at(12, &mut buf).await.unwrap(), 0);
    assert_eq!(log.lock().unwrap().len(), 1);
    server.abort();
}
#[tokio::test]
async fn rejects_nonmedia_response_bad_ranges_and_private_redirect_before_reading() {
    for data in [
        response(
            "200 OK",
            "Content-Type: text/html\r\nContent-Length: 5\r\n",
            b"error",
        ),
        response(
            "206 Partial Content",
            "Content-Type: video/mp4\r\nContent-Range: bytes 8-12/50\r\nContent-Length: 5\r\n",
            b"12345",
        ),
        response(
            "302 Found",
            "Location: http://127.0.0.1/private\r\nContent-Length: 0\r\n",
            b"",
        ),
    ] {
        let (http, log, server) = fixture(Arc::new(move |_| data.clone())).await;
        assert!(
            protect(&json!({"url":"http://movie.example/film"}), "test", &http)
                .unwrap()
                .video
                .open()
                .await
                .is_err()
        );
        assert_eq!(log.lock().unwrap().len(), 1);
        server.abort();
    }
}
#[test]
fn only_plain_ncm_audio_cdn_links_are_upgraded_to_tls() {
    let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
    let ncm = GrantedMedia::song(&http, "http://m10.music.126.net/x/a.mp3?sig=1", None).unwrap();
    assert_eq!(ncm.url.as_str(), "https://m10.music.126.net/x/a.mp3?sig=1");
    assert_eq!(ncm.plain_fallback.as_ref().map(Url::as_str), Some("http://m10.music.126.net/x/a.mp3?sig=1"));
    for kept in [
        "http://cdn.example/a.mp3",
        "http://fakemusic.126.net/a.mp3",
        "http://music.126.net.example/a.mp3",
        "http://m10.music.126.net:8080/a.mp3",
        "https://m10.music.126.net/a.mp3",
    ] {
        let g = GrantedMedia::song(&http, kept, None).unwrap();
        assert_eq!(g.url.as_str(), kept);
        assert!(g.plain_fallback.is_none(), "{kept}");
    }
}
#[tokio::test]
async fn ncm_audio_falls_back_to_the_provider_link_when_tls_is_unavailable() {
    let audio = |h: &str| {
        if h.starts_with("connect ") {
            return response("502 Bad Gateway", "Content-Length: 0\r\n", &[]);
        }
        response("206 Partial Content", "Content-Type: audio/mpeg\r\nContent-Range: bytes 0-3/4\r\nContent-Length: 4\r\n", b"ID3\0")
    };
    let (http, log, server) = fixture(Arc::new(audio)).await;
    let r = GrantedMedia::song(&http, "http://m10.music.126.net/x/a.mp3", None).unwrap().open().await.unwrap();
    assert_eq!(r.byte_len(), 4);
    {
        let used = log.lock().unwrap();
        assert!(used[0].starts_with("connect m10.music.126.net:443 "), "{}", used[0]);
        assert!(used[1].starts_with("get http://m10.music.126.net/x/a.mp3 "), "{}", used[1]);
        assert!(used[1].contains("referer: https://music.163.com/"));
    }
    server.abort();

    // When both routes fail, the HTTP status survives so an expired link can still be refreshed.
    let (http, _, server) = fixture(Arc::new(|h: &str| {
        if h.starts_with("connect ") {
            return response("502 Bad Gateway", "Content-Length: 0\r\n", &[]);
        }
        response("500 Internal Server Error", "Content-Length: 0\r\n", &[])
    }))
    .await;
    let Err(error) = GrantedMedia::song(&http, "http://m10.music.126.net/x/a.mp3", None).unwrap().open().await else {
        panic!("both routes failed in the fixture")
    };
    assert_eq!(media_http_status(&error), Some(500));
    server.abort();
}

#[test]
fn tun_placeholder_addresses_are_accepted_only_from_the_resolver() {
    let accepted = |s: &str| resolved_ip(s.parse().unwrap());
    for ip in ["198.18.0.111", "198.19.255.254", "::ffff:198.18.0.1", "1.1.1.1"] {
        assert!(accepted(ip), "{ip}");
    }
    for ip in ["127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "::1", "fd00::1", "::ffff:192.168.1.1"] {
        assert!(!accepted(ip), "{ip}");
    }
    assert!(parse("https://198.18.0.111/a.flac").is_none());
}

#[test]
fn official_audio_prefers_tls_and_only_kugou_keeps_its_plain_link() {
    use crate::runtime::official_transport::Provider;
    let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
    let candidates = |provider, url: &str| {
        GrantedMedia::official_audio(&http, provider, &[url.into()], "", "agent").map(|g| {
            let plan = g.provider_audio.unwrap();
            plan.candidates.iter().map(Url::to_string).collect::<Vec<_>>()
        })
    };
    assert_eq!(
        candidates(Provider::Kugou, "http://fs.youthandroid.kugou.com/a.mp3").unwrap(),
        ["https://fs.youthandroid.kugou.com/a.mp3", "http://fs.youthandroid.kugou.com/a.mp3"]
    );
    assert_eq!(
        candidates(Provider::Kugou, "https://sharefs.kugou.com/a.mp3").unwrap(),
        ["https://sharefs.kugou.com/a.mp3"]
    );
    assert_eq!(
        candidates(Provider::QqMusic, "http://dl.stream.qqmusic.qq.com/a.mp3").unwrap(),
        ["https://dl.stream.qqmusic.qq.com/a.mp3"]
    );
    assert!(candidates(Provider::Kugou, "http://kugou.com.example.org/a.mp3").is_none());
}
