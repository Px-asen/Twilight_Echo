//! Local RSS and byte-range WAV origin. Only the named synthetic endpoints are served.
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
pub(super) struct Feed {
    pub base: String,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}
impl Feed {
    pub fn start(out: &std::path::Path) -> anyhow::Result<Self> {
        let sock = TcpListener::bind(("127.0.0.1", 0))?;
        sock.set_nonblocking(true)?;
        let base = format!("http://{}", sock.local_addr()?);
        let mut wave = b"RIFF".to_vec();
        let data = 32 * 48000u32 * 2;
        wave.extend((36 + data).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(48000u32.to_le_bytes());
        wave.extend(96000u32.to_le_bytes());
        wave.extend(2u16.to_le_bytes());
        wave.extend(16u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(data.to_le_bytes());
        wave.resize(data as usize + 44, 0);
        std::fs::write(out.join("silent.wav"), &wave)?;
        let wav = Arc::new(wave);
        let mut rss = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>回声电台</title><itunes:author>听感编辑部</itunes:author><description>本机节目测试</description>"#,
        );
        for (i, (id, title)) in [
            ("first", "第一集 · 打开窗"),
            ("middle", "第二集 · 雨声"),
            ("last", "第三集 · 夜归"),
            ("broken", "第四集 · 暂时不可用"),
        ]
        .iter()
        .enumerate()
        {
            rss.push_str(&format!(r#"<item><guid isPermaLink="false">{id}</guid><title>{title}</title><description>第 {} 集 · 本机节目</description><pubDate>Mon, {} Nov 2025 08:00:00 +0000</pubDate><itunes:duration>00:00:32</itunes:duration><enclosure url="{base}/{id}.wav" length="{}" type="audio/wav"/></item>"#,i+1,24-i,wav.len()));
        }
        rss.push_str("</channel></rss>");
        std::fs::write(out.join("feed.xml"), &rss)?;
        let rss = Arc::new(rss.into_bytes());
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        let trace = Arc::new(std::sync::Mutex::new(std::fs::File::create(
            out.join("http.ndjson"),
        )?));
        let worker = std::thread::spawn(move || {
            while !quit.load(Ordering::Acquire) {
                match sock.accept() {
                    Ok((c, _)) => {
                        let (w, r, trace) = (wav.clone(), rss.clone(), trace.clone());
                        std::thread::spawn(move || {
                            if let Err(e) = serve(c, &w, &r, &trace) {
                                let _ = writeln!(
                                    trace.lock().unwrap(),
                                    "{}",
                                    serde_json::json!({"ioError":e.to_string()})
                                );
                            }
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(8))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            base,
            stop,
            worker: Some(worker),
        })
    }
}
fn serve(
    mut c: TcpStream,
    wav: &[u8],
    rss: &[u8],
    trace: &std::sync::Mutex<std::fs::File>,
) -> std::io::Result<()> {
    c.set_nonblocking(false)?;
    c.set_read_timeout(Some(Duration::from_secs(2)))?;
    c.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut bytes = Vec::new();
    let mut buf = [0; 2048];
    while bytes.len() < 16384 && !bytes.windows(4).any(|s| s == b"\r\n\r\n") {
        let n = c.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    let raw = String::from_utf8_lossy(&bytes);
    let mut request = raw.lines().next().unwrap_or("").split_whitespace();
    let method = request.next().unwrap_or("");
    let path = request.next().unwrap_or("");
    let (data, ty) = match path {
        "/feed.xml" => (rss, "application/rss+xml; charset=utf-8"),
        "/first.wav" | "/middle.wav" | "/last.wav" => (wav, "audio/wav"),
        "/broken.wav" => (&b"not an audio stream"[..], "audio/wav"),
        _ => {
            c.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )?;
            return Ok(());
        }
    };
    let range = raw
        .lines()
        .filter_map(|s| s.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("range"))
        .and_then(|(_, v)| v.trim().strip_prefix("bytes="))
        .and_then(|v| v.split_once('-'))
        .and_then(|(a, b)| {
            Some((
                a.parse::<usize>().ok()?,
                b.parse::<usize>()
                    .unwrap_or(data.len() - 1)
                    .min(data.len() - 1),
            ))
        });
    let _ = writeln!(
        trace.lock().unwrap(),
        "{}",
        serde_json::json!({"path":path,"method":method,"range":range})
    );
    let (a, b) = range.unwrap_or((0, data.len() - 1));
    if a > b {
        c.write_all(
            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    let status = if range.is_some() {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    let hdr = if range.is_some() {
        format!("Content-Range: bytes {a}-{b}/{}\r\n", data.len())
    } else {
        String::new()
    };
    write!(
        c,
        "HTTP/1.1 {status}\r\nContent-Type: {ty}\r\nContent-Length: {}\r\n{hdr}Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
        b - a + 1
    )?;
    if method != "HEAD" {
        c.write_all(&data[a..=b])?
    }
    Ok(())
}
