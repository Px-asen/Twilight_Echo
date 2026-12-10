use image::{ImageFormat, Rgb, RgbImage};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::{
    ArtworkSize as Size, TwilightRuntime, TwilightRuntimeConfig,
    twilight_plugins::proxy::{ProxyConfig, ProxyMode},
};

fn png() -> Vec<u8> {
    let mut b = Cursor::new(Vec::new());
    RgbImage::from_fn(1400, 700, |x, _| {
        if x < 700 {
            Rgb([240, 170, 80])
        } else {
            Rgb([26, 60, 70])
        }
    })
    .write_to(&mut b, ImageFormat::Png)
    .unwrap();
    b.into_inner()
}
async fn display(rt: &Arc<TwilightRuntime>, src: &str, size: Size) -> String {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Some(uri) = rt.artwork().observe(src, size) {
                return uri.to_string();
            }
            tokio::time::sleep(Duration::from_millis(12)).await;
        }
    })
    .await
    .unwrap()
}
fn extent(uri: &str) -> (u32, u32) {
    use base64::Engine as _;
    if uri.starts_with("data:") {
        let data = base64::engine::general_purpose::STANDARD
            .decode(uri.split_once(',').unwrap().1)
            .unwrap();
        image::ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap()
    } else {
        image::image_dimensions(url::Url::parse(uri).unwrap().to_file_path().unwrap()).unwrap()
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn one_origin_serves_four_real_sizes_and_respects_offline_and_no_store() {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let history = Arc::new(Mutex::new(Vec::new()));
    let hits = history.clone();
    let data = Arc::new(png());
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = tcp.accept().await {
            let data = data.clone();
            let hits = hits.clone();
            tokio::spawn(async move {
                let mut msg = vec![];
                let mut buf = [0; 2048];
                while !msg.windows(4).any(|b| b == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    msg.extend_from_slice(&buf[..n]);
                }
                let req = String::from_utf8(msg).unwrap();
                let uri = req.split_whitespace().nth(1).unwrap().to_string();
                hits.lock().unwrap().push(uri.clone());
                assert!(!req.to_lowercase().contains("cookie:"));
                assert!(!req.to_lowercase().contains("authorization:"));
                if uri.contains("/damaged") {
                    // A complete PNG header with missing pixels must never poison the persistent cache.
                    let bad = &data[..33];
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bad.len()
                    );
                    stream.write_all(head.as_bytes()).await.unwrap();
                    stream.write_all(bad).await.unwrap();
                    return;
                }
                if uri.contains("/redirect") {
                    stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://jacket.example/front.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                    return;
                }
                let policy = if uri.contains("private") {
                    "private, no-store"
                } else {
                    "public, max-age=604800"
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: {policy}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(&data).await.unwrap();
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let mut config = TwilightRuntimeConfig::isolated(dir.path(), None);
    config.proxy = Some(ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some(format!("http://{addr}")),
        no_proxy: Some("localhost".into()),
        ..Default::default()
    });
    config.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(config.clone()).unwrap();
    let url = "http://jacket.example/redirect";
    let handle = rt.artwork().grant(url).unwrap();
    let (row, grid, full, scene) = tokio::join!(
        display(&rt, url, Size::Row),
        display(&rt, &handle, Size::Grid),
        display(&rt, url, Size::Full),
        display(&rt, url, Size::Scene)
    );
    assert_eq!(
        (extent(&row), extent(&grid), extent(&full), extent(&scene)),
        ((128, 64), (256, 128), (500, 250), (1024, 512))
    );
    assert_eq!(
        history.lock().unwrap().len(),
        2,
        "one redirect, one complete response"
    );
    let root = rt.app().settings().cover_cache_root().unwrap();
    let entries = || {
        std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|s| s == "remote"))
            .count()
    };
    assert_eq!(entries(), 1);
    let before = rt.artwork().revision();
    rt.artwork()
        .observe("http://jacket.example/damaged", Size::Row);
    tokio::time::timeout(Duration::from_secs(5), async {
        while before == rt.artwork().revision() {
            tokio::time::sleep(Duration::from_millis(10)).await
        }
    })
    .await
    .unwrap();
    for _ in 0..50 {
        assert!(
            rt.artwork()
                .observe("http://jacket.example/damaged", Size::Row)
                .is_none()
        );
    }
    assert_eq!(
        history
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.ends_with("/damaged"))
            .count(),
        2
    );
    assert_eq!(entries(), 1);
    let private = display(&rt, "http://jacket.example/private", Size::Grid).await;
    assert!(private.starts_with("data:image/"));
    assert_eq!(extent(&private), (256, 128));
    assert_eq!(entries(), 1);
    rt.app()
        .update_settings(|s| s.cache_policy.cover = false)
        .unwrap();
    assert!(
        display(&rt, "http://jacket.example/disabled", Size::Grid)
            .await
            .starts_with("data:")
    );
    assert_eq!(entries(), 1);
    rt.app()
        .update_settings(|s| s.cache_policy.cover = true)
        .unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    server.abort();
    let reopened = TwilightRuntime::new(config).unwrap();
    assert_eq!(extent(&display(&reopened, url, Size::Row).await), (128, 64));
    reopened.shutdown_async().await.unwrap();
}
