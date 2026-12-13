//! Range-serving WAV in a loopback HTTP proxy for offline, genuinely decoded queue tests.
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::twilight_plugins::proxy::{ProxyConfig, ProxyMode};

pub struct ReadBarrier {
    pub recording: &'static str,
    pub started: Notify,
    pub resume: Notify,
}

pub async fn serve() -> (ProxyConfig, tokio::task::JoinHandle<()>) {
    serve_with_barrier(None).await
}

pub async fn serve_with_barrier(
    barrier: Option<Arc<ReadBarrier>>,
) -> (ProxyConfig, tokio::task::JoinHandle<()>) {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", tcp.local_addr().unwrap());
    let n = 48000u32 * 2 * 20;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + n).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend(96000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(n.to_le_bytes());
    bytes.resize(n as usize + 44, 0);
    if barrier.is_some() {
        for (frame, sample) in bytes[44..].chunks_exact_mut(2).enumerate() {
            let tone = ((frame as f32 * std::f32::consts::TAU / 100.0).sin() * 12_000.0) as i16;
            sample.copy_from_slice(&tone.to_le_bytes());
        }
    }
    let bytes = Arc::new(bytes);
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = tcp.accept().await {
            let bytes = bytes.clone();
            let barrier = barrier.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0; 2048];
                while !req.windows(4).any(|v| v == b"\r\n\r\n") {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 || req.len() > 32768 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n])
                }
                let req = String::from_utf8(req).unwrap();
                assert!(
                    req.split_whitespace()
                        .nth(1)
                        .unwrap()
                        .starts_with("http://recordings.example/song.wav?")
                );
                let bytespec = req
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("range: bytes=")
                            .map(str::to_owned)
                    })
                    .unwrap();
                let (a, b) = bytespec.split_once('-').unwrap();
                let a = a.parse::<usize>().unwrap();
                let b = b.parse::<usize>().unwrap().min(bytes.len() - 1);
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",
                    b - a + 1,
                    bytes.len()
                );
                let _ = s.write_all(header.as_bytes()).await;
                if let Some(barrier) = barrier
                    && req.split_whitespace().nth(1).is_some_and(|url| {
                        url.split_once('?').is_some_and(|(_, query)| {
                            query.split('&').any(|param| param == barrier.recording)
                        })
                    })
                {
                    barrier.started.notify_one();
                    barrier.resume.notified().await;
                }
                let _ = s.write_all(&bytes[a..=b]).await;
            });
        }
    });
    (
        ProxyConfig {
            mode: ProxyMode::Custom,
            custom_url: Some(url),
            no_proxy: Some("localhost".into()),
            ..Default::default()
        },
        task,
    )
}

/// Before any transport gesture, pin both the output router and decoder to the in-memory sink.
pub fn bridge(
    rt: &twilight_core::TwilightRuntime,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use twilight_core::tae::{OutputBackend, OutputConfig};
    let n = rt
        .app()
        .playback()
        .native()
        .ok_or("fixture has no native engine")?;
    let config = OutputConfig {
        output: OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    n.engine.set_output_backend(&config.output)?;
    n.engine.set_output_device(&config.device_id)?;
    n.engine.set_output_config(&config)?;
    rt.app().playback().apply_output_config(config)?;
    if n.router.committed_config().output.as_str() != "bridge-pcm"
        || n.engine.playback_info()?.output_info.actual_backend != "bridge-pcm"
    {
        return Err("fixture must not use physical audio".into());
    }
    Ok(())
}
