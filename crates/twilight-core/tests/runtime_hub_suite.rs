use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::Mutex;
use serde_json::{Value, json};
use tae::types::OutputConfig;
use tae::{Engine, InputProvider};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use twilight_bridge::{
    BridgeAudioFormat, BridgeAudioPacket, BridgeOutputClock, BridgeReceiverFacts,
    BridgeReceiverServer, BridgeReceiverSink, BridgeSourceTimeline, BridgeTimedStartFacts,
    BridgeWireFormat, CastDeviceInfo, CastProtocol, MemberObservation, PlayerRemoteCommand,
    RemoteHttpServerConfig, RemoteServerMode, RemoteTlsIdentity, SyncGroupDescriptor,
    SyncGroupMember, SyncGroupMemberOutput, SyncGroupPhase, generate_bridge_token, monotonic_ms,
};
use twilight_core::{
    ActiveAudioZone, TrackLyricsRequest, TwilightRuntime, TwilightRuntimeConfig,
    UnifiedSearchOptions, build_network_entry_uri, parse_network_entry_uri,
};
use twilight_db::library::{TrackInput, upsert_tracks};
use twilight_db::personal::{PlaylistItemInput, upsert_playlist};
use twilight_media::lyrics::LyricSource;
use twilight_network::{
    InMemoryVaultCodec, NetworkCredentialKind, NetworkEntry, NetworkEntryKind,
    NetworkEntryMetadata, NetworkProtocol, NetworkSourceProfileInput, RadioStationInput,
    WebdavScheme, build_network_entry_id,
};
use twilight_plugins::{
    ExperienceActionEvent, INTERNAL_NCM_PLUGIN_ID, NcmGatewayConfig, NcmListeningReportInput,
    PluginManager, ProxyConfig, ProxyMode,
};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn build_wav_bytes(duration_seconds: f64) -> Vec<u8> {
    let sample_rate = 44_100u32;
    let channels = 2u16;
    let bits_per_sample = 16u16;
    let frames = ((duration_seconds.max(0.2)) * f64::from(sample_rate)).round() as u32;
    let data_bytes = frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let riff_size = 36 + data_bytes;

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..frames {
        let phase = 2.0 * std::f64::consts::PI * 440.0 * (f64::from(i) / f64::from(sample_rate));
        let sample = (phase.sin() * 6_000.0).round() as i16;
        let bytes = sample.to_le_bytes();
        out.extend_from_slice(&bytes);
        out.extend_from_slice(&bytes);
    }
    out
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target);
        } else {
            fs::copy(&p, &target).unwrap();
        }
    }
}

async fn read_http_request(
    sock: &mut TcpStream,
) -> (String, String, HashMap<String, String>, Vec<u8>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        let n = sock.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none()
            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
            let hdr_str = String::from_utf8_lossy(&buf[..pos + 4]);
            for line in hdr_str.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }
        if let Some(he) = header_end
            && buf.len() >= he + content_len
        {
            break;
        }
    }
    let he = header_end.unwrap_or(buf.len());
    let hdr_str = String::from_utf8_lossy(&buf[..he]).to_string();
    let mut lines = hdr_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let body = buf[he..buf.len().min(he + content_len)].to_vec();
    (method, target, headers, body)
}

async fn http_loopback_call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    bearer_token: Option<&str>,
    json_body: Option<&Value>,
) -> (u16, Value) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let body_bytes = json_body
        .map(|v| serde_json::to_vec(v).unwrap())
        .unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(tok) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if json_body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n", body_bytes.len()));
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(&body_bytes).await.unwrap();
    }
    stream.flush().await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let hdr_text = String::from_utf8_lossy(&raw[..split]);
    let status = hdr_text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_slice = if split + 4 <= raw.len() {
        &raw[split + 4..]
    } else {
        &[]
    };
    let parsed = serde_json::from_slice(body_slice).unwrap_or(Value::Null);
    (status, parsed)
}

fn make_local_track(id: &str, title: &str, artist: &str, album: &str, path: &Path) -> TrackInput {
    let path_str = path.to_string_lossy().to_string();
    TrackInput {
        id: id.to_string(),
        file_key: format!("fk:{id}"),
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        file_path: path_str,
        duration: 1.0,
        bitrate: Some(1411),
        sample_rate: Some(44_100),
        bits_per_sample: Some(16),
        channels: Some(2),
        codec: "WAV".to_string(),
        is_lossless: true,
        source: "local".to_string(),
        added_at: 1_700_000_000_000,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runtime_network_sources_input_provider_stream_cached_and_native_tae_playback() {
    let tmp = TempDir::new().unwrap();
    let wav_bytes = Arc::new(build_wav_bytes(0.8));
    let range_hits = Arc::new(AtomicU64::new(0));

    // Start real loopback WebDAV server supporting PROPFIND + GET + Range 206.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let webdav_addr = listener.local_addr().unwrap();
    let wav_ref = Arc::clone(&wav_bytes);
    let hits_ref = Arc::clone(&range_hits);
    let webdav_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let wav = Arc::clone(&wav_ref);
            let hits = Arc::clone(&hits_ref);
            tokio::spawn(async move {
                let (method, target, headers, _body) = read_http_request(&mut sock).await;
                let path = target.split('?').next().unwrap_or("/");
                if method == "PROPFIND" {
                    let xml = if path.ends_with(".wav") {
                        format!(
                            r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/music/echo-tone.wav</d:href>
    <d:propstat>
      <d:prop>
        <d:getcontentlength>{}</d:getcontentlength>
        <d:getcontenttype>audio/wav</d:getcontenttype>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#,
                            wav.len()
                        )
                    } else {
                        format!(
                            r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/music/</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
  <d:response>
    <d:href>/music/echo-tone.wav</d:href>
    <d:propstat>
      <d:prop>
        <d:getcontentlength>{}</d:getcontentlength>
        <d:getcontenttype>audio/wav</d:getcontenttype>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#,
                            wav.len()
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        xml.len(),
                        xml
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if method == "GET" && path.ends_with("echo-tone.wav") {
                    if let Some(range_hdr) = headers.get("range")
                        && let Some(spec) = range_hdr.strip_prefix("bytes=")
                    {
                        hits.fetch_add(1, Ordering::Relaxed);
                        let (start_s, end_s) = spec.split_once('-').unwrap_or(("0", ""));
                        let start = start_s.parse::<usize>().unwrap_or(0).min(wav.len());
                        let end = if end_s.is_empty() {
                            wav.len().saturating_sub(1)
                        } else {
                            end_s
                                .parse::<usize>()
                                .unwrap_or(wav.len().saturating_sub(1))
                                .min(wav.len().saturating_sub(1))
                        };
                        let slice = &wav[start..=end];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start,
                            end,
                            wav.len(),
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            wav.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&wav).await;
                    }
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let engine = Arc::new(Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), Some(engine));
    cfg.network_vault = Some(Arc::new(InMemoryVaultCodec::default()));
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(tmp.path().join("no-bundled"));
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    // Create anonymous WebDAV profile with custom base path `/music`.
    let profile = rt
        .network_sources()
        .create_profile(NetworkSourceProfileInput {
            id: None,
            name: "NAS WebDAV".into(),
            protocol: NetworkProtocol::Webdav,
            host: "127.0.0.1".into(),
            port: Some(webdav_addr.port()),
            base_path: Some("/music".into()),
            share_name: None,
            export_path: None,
            device_url: None,
            webdav_scheme: Some(WebdavScheme::Http),
            options: None,
            bookmarks: None,
            credential_kind: NetworkCredentialKind::Anonymous,
            username: None,
            password: None,
            private_key_path: None,
            passphrase: None,
        })
        .await
        .unwrap();

    let scan = rt
        .scan_network_directory(&profile.id, Some("/music"))
        .await
        .unwrap();
    assert_eq!(scan.audio_entries, 1);

    let hits = rt
        .network_sources()
        .search_library(Some(&profile.id), "echo-tone", 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let entry = hits[0].clone();

    // Verify URI build/parse helpers & live streaming SeekableInputStream (sequential + seek).
    let stream_uri = build_network_entry_uri(&profile.id, &entry.id, true);
    assert_eq!(
        parse_network_entry_uri(&stream_uri),
        Some((profile.id.clone(), entry.id.clone(), true))
    );
    let stream = rt
        .network_input_provider()
        .open(&stream_uri)
        .expect("custom input provider must open twilight-network:// stream URI");
    assert_eq!(stream.size(), wav_bytes.len() as i64);
    let mut head = [0u8; 12];
    let n1 = stream.read_at(0, &mut head);
    assert_eq!(n1, 12);
    assert_eq!(&head[0..4], b"RIFF");
    let mut mid = [0u8; 16];
    let n2 = stream.read_at(44, &mut mid);
    assert_eq!(n2, 16);
    assert_eq!(&mid, &wav_bytes[44..60]);
    assert_eq!(range_hits.load(Ordering::Relaxed), 1);

    // Sequential continuation at offset 60 reuses open stream without issuing another HTTP Range.
    let mut seq_next = [0u8; 8];
    assert_eq!(stream.read_at(60, &mut seq_next), 8);
    assert_eq!(&seq_next, &wav_bytes[60..68]);
    assert_eq!(range_hits.load(Ordering::Relaxed), 1);

    // Backward random seek jumps cleanly via Range: bytes=8-.
    let mut back = [0u8; 4];
    assert_eq!(stream.read_at(8, &mut back), 4);
    assert_eq!(&back, b"WAVE");
    assert_eq!(range_hits.load(Ordering::Relaxed), 2);
    stream.cancel();
    assert_eq!(stream.read_at(0, &mut head), -1);

    // Verify cached playback + queueing via CoreNetworkInputProvider (`prefer_cache = true`, custom URI).
    let (play_state, _plan) = rt
        .play_network_entry(&entry, true, true, true)
        .await
        .unwrap();
    assert_eq!(
        play_state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.clone()),
        Some(format!("net:{}:{}", entry.profile_id, entry.id))
    );

    // Now test cached file opening returns local_path() cleanly.
    let cache_uri = build_network_entry_uri(&profile.id, &entry.id, false);
    let cached_stream = rt
        .network_input_provider()
        .open(&cache_uri)
        .expect("cached open succeeds");
    assert!(cached_stream.local_path().is_some());
    let mut cached_hdr = [0u8; 4];
    assert_eq!(cached_stream.read_at(0, &mut cached_hdr), 4);
    assert_eq!(&cached_hdr, b"RIFF");

    rt.shutdown_async().await.unwrap();
    webdav_srv.abort();
}

#[tokio::test]
async fn runtime_radio_podcasts_and_unified_search() {
    let tmp = TempDir::new().unwrap();

    // Loopback mock serving RadioBrowser JSON + Podcast RSS XML + audio enclosure.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let media_addr = listener.local_addr().unwrap();
    let base_url = format!("http://{media_addr}");
    let base_ref = base_url.clone();
    let media_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let base = base_ref.clone();
            tokio::spawn(async move {
                let (_m, target, _hdrs, _body) = read_http_request(&mut sock).await;
                if target.starts_with("/json/stations/byname/") {
                    let body = json!([{
                        "stationuuid": "rb-1",
                        "name": "Twilight Jazz FM",
                        "url_resolved": format!("{base}/stream/jazz.mp3"),
                        "country": "JP",
                        "codec": "MP3",
                        "bitrate": 320,
                        "tags": "jazz,ambient"
                    }])
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if target == "/feed.xml" {
                    let xml = format!(
                        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Twilight Mastering Cast</title>
    <itunes:author>Echo Studio</itunes:author>
    <item>
      <guid>ep-twilight-1</guid>
      <title>Twilight Acoustic Session 01</title>
      <description>Deep dive into DSD and binaural acoustics</description>
      <enclosure url="{base}/pod/ep1.mp3" type="audio/mpeg" length="123456"/>
      <itunes:duration>03:20</itunes:duration>
    </item>
  </channel>
</rss>"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        xml.len(),
                        xml
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    // Drop a minimal search mediaProvider plugin to test unified provider hits.
    let plugins_dir = tmp.path().join("plugins");
    let search_plugin_dir = plugins_dir.join("mock-search");
    fs::create_dir_all(&search_plugin_dir).unwrap();
    fs::write(
        search_plugin_dir.join("plugin.json"),
        json!({
            "id": "com.example.searchmock",
            "name": "Search Mock",
            "version": "1.0.0",
            "description": "Search Mock Provider",
            "author": "Test",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.20.0" },
            "apiVersion": 4,
            "permissions": []
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        search_plugin_dir.join("index.js"),
        r#"
module.exports = {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: 'mockstream',
      name: 'Mock Stream',
      capabilities: ['search'],
      async searchSongs(query, limit) {
        return {
          items: [{ id: 's-1', title: 'Twilight Stream Hit', query, limit }],
          total: 1
        };
      }
    });
  }
};
"#,
    )
    .unwrap();

    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.plugins_dir = Some(plugins_dir);
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    cfg.radio_mirrors = Some(vec![base_url.clone()]);
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.set_plugin_enabled("com.example.searchmock", true)
        .await
        .unwrap();
    rt.plugin_manager()
        .ensure_plugin_active("com.example.searchmock")
        .await
        .unwrap();

    // Seed 1 local track, 1 network library entry, 1 saved radio station, and 1 podcast subscription.
    let wav_path = tmp.path().join("local-twilight.wav");
    {
        let mut f = File::create(&wav_path).unwrap();
        f.write_all(&build_wav_bytes(0.3)).unwrap();
    }
    upsert_tracks(
        rt.app().db(),
        &[make_local_track(
            "loc-1",
            "Twilight Echoes",
            "Local Ensemble",
            "Echo LP",
            &wav_path,
        )],
    )
    .unwrap();

    let lib_json = rt
        .app()
        .paths()
        .data_dir
        .join("network-sources")
        .join("library.json");
    fs::create_dir_all(lib_json.parent().unwrap()).unwrap();
    let net_entry = NetworkEntry {
        id: build_network_entry_id(
            NetworkProtocol::Webdav,
            "/music/twilight-nas.flac",
            "prof-1",
        )
        .unwrap(),
        profile_id: "prof-1".into(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/music/twilight-nas.flac".into(),
        parent_path: "/music".into(),
        name: "twilight-nas.flac".into(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(2048),
        mtime_ms: None,
        mime_type: Some("audio/flac".into()),
        metadata: Some(NetworkEntryMetadata {
            title: Some("Twilight Over NAS".into()),
            ..Default::default()
        }),
        playback_url: None,
    };
    fs::write(
        &lib_json,
        json!({
            "prof-1": {
                "roots": ["/music"],
                "entries": [net_entry]
            }
        })
        .to_string(),
    )
    .unwrap();

    let station = rt
        .radio()
        .add_station(RadioStationInput {
            name: "Twilight Ambient Radio".into(),
            url: format!("{base_url}/stream/ambient.mp3"),
            homepage_url: None,
            favicon_url: None,
            country: Some("US".into()),
            language: Some("en".into()),
            codec: Some("MP3".into()),
            bitrate: Some(256),
            tags: vec!["ambient".into(), "twilight".into()],
            source_station_uuid: None,
            allow_insecure_http: true,
        })
        .await
        .unwrap();

    let sub = rt
        .podcasts()
        .subscribe(&format!("{base_url}/feed.xml"), true)
        .await
        .unwrap();
    assert_eq!(sub.episodes.len(), 1);

    let unified = rt
        .search_unified(&UnifiedSearchOptions {
            query: "Twilight".into(),
            include_radio_browser: true,
            ..Default::default()
        })
        .await
        .unwrap();

    assert_eq!(unified.local_tracks.len(), 1);
    assert_eq!(unified.network_entries.len(), 1);
    assert_eq!(unified.saved_radio_stations.len(), 1);
    assert_eq!(unified.remote_radio_stations.len(), 1);
    assert_eq!(unified.podcast_episodes.len(), 1);
    assert_eq!(unified.provider_hits.len(), 1);
    assert_eq!(unified.provider_hits[0].provider_id, "mockstream");

    let radio_state = rt.play_radio_station(&station, false).await.unwrap();
    assert_eq!(
        radio_state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some(format!("radio:{}", station.id).as_str())
    );
    let pod_state = rt
        .play_podcast_episode(&sub, &sub.episodes[0], true)
        .await
        .unwrap();
    assert_eq!(
        pod_state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some(format!("podcast:{}:{}", sub.id, sub.episodes[0].id).as_str())
    );

    rt.shutdown_async().await.unwrap();
    media_srv.abort();
}

#[tokio::test]
async fn runtime_ncm_provider_qr_lyrics_priority_and_listening_sync() {
    let tmp = TempDir::new().unwrap();
    let bundled_dir = tmp.path().join("bundled");
    copy_dir_recursive(
        &workspace_root().join("resources/plugins/ncm-provider"),
        &bundled_dir.join("ncm-provider"),
    );

    let scrobble_parts = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let scrobble_ref = Arc::clone(&scrobble_parts);

    let ncm_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let scrobble = Arc::clone(&scrobble_ref);
            tokio::spawn(async move {
                let (_m, target, _hdrs, body) = read_http_request(&mut sock).await;
                let mut extra_headers = String::new();
                let payload = if target.contains("/login/qrcode/unikey") {
                    json!({ "code": 200, "unikey": "hub-qr-key" }).to_string()
                } else if target.contains("/login/qrcode/client/login") {
                    extra_headers.push_str("Set-Cookie: MUSIC_U=hub+cookie==; Path=/\r\n");
                    extra_headers.push_str("Set-Cookie: __csrf=csrf+hub; Path=/\r\n");
                    json!({ "code": 803, "message": "授权登陆成功" }).to_string()
                } else if target.contains("/weapi/w/nuser/account/get") {
                    json!({
                        "code": 200,
                        "profile": { "userId": 8848, "nickname": "HubTester" }
                    })
                    .to_string()
                } else if target.contains("/eapi/song/enhance/player/url/v1") {
                    json!({
                        "code": 200,
                        "data": [{
                            "id": 3001,
                            "url": "https://cdn.example/3001.flac",
                            "br": 999000,
                            "type": "flac",
                            "level": "lossless"
                        }]
                    })
                    .to_string()
                } else if target.contains("/eapi/song/lyric/v1")
                    || target.contains("/eapi/song/lyric")
                {
                    // Plaintext JSON also exercises `eapi_res_decrypt(...).unwrap_or(raw_bytes)`.
                    json!({
                        "code": 200,
                        "lrc": { "lyric": "[00:01.00]Provider Fallback Lyric\n" },
                        "tlyric": { "lyric": "[00:01.00]供应商回退歌词\n" }
                    })
                    .to_string()
                } else if target.contains("/api/clientlog/encrypt/upload") {
                    let s = String::from_utf8_lossy(&body);
                    if let Some(pos) = s.find("filename=\"") {
                        let name = s[pos + 10..].split('"').next().unwrap_or("");
                        scrobble.lock().push(name.to_string());
                    }
                    json!({ "code": 200 }).to_string()
                } else {
                    json!({ "code": 200 }).to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.bundled_plugins_dir = Some(bundled_dir);
    cfg.allow_loopback_http = true;
    cfg.official_ncm_login_available = false;
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    });
    cfg.ncm_gateway_config = NcmGatewayConfig {
        domain: base.clone(),
        api_domain: base.clone(),
        xeapi_domain: base.clone(),
        clientlog_domain: base.clone(),
        nos_upload_domain: base.clone(),
        allow_loopback_http: true,
        ..Default::default()
    };

    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    let providers = rt.list_providers().await;
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].plugin_id, INTERNAL_NCM_PLUGIN_ID);

    // 1. QR login flow via bundled `ncm-provider`.
    let qr = rt.ncm_start_qr_login().await.unwrap();
    assert_eq!(qr["key"], "hub-qr-key");
    let qr_status = rt.ncm_check_qr_login("hub-qr-key").await.unwrap();
    assert_eq!(qr_status.body["code"], 803);

    // 2. Provider playback URL resolution + NcmSongCache canonical key check.
    let track_dto = json!({
        "id": "ncm:3001",
        "ncmSongId": 3001,
        "providerId": "ncm",
        "title": "Echoes of Hub",
        "artist": "Twilight"
    });
    let url_res = rt
        .resolve_provider_playback_url(INTERNAL_NCM_PLUGIN_ID, "ncm", &track_dto, None)
        .await
        .unwrap();
    assert_eq!(url_res["streamUrl"], "https://cdn.example/3001.flac");
    let (key, cache_path) =
        rt.ncm_song_cache()
            .target_path_for("3001", "lossless", "https://cdn.example/3001.flac");
    assert!(key.ends_with(".flac"));
    assert!(cache_path.ends_with(&key));

    // 3. Lyrics priority `[0] manual > [1] local/AMLL > [2] provider/online`.
    let amll_session = rt
        .resolve_track_lyrics_with_providers(
            TrackLyricsRequest {
                track_id: "track-amll".into(),
                amll_ttml: Some(
                    r#"<tt><body><div><p begin="00:01.00" end="00:04.00">AMLL Line</p></div></body></tt>"#
                        .into(),
                ),
                ..Default::default()
            },
            Some((INTERNAL_NCM_PLUGIN_ID, "ncm", track_dto.clone())),
            false,
        )
        .await;
    assert_eq!(amll_session.original_source, Some(LyricSource::Amll));
    assert_eq!(amll_session.lines[0].text, "AMLL Line");

    let provider_session = rt
        .resolve_track_lyrics_with_providers(
            TrackLyricsRequest {
                track_id: "ncm:3001".into(),
                ..Default::default()
            },
            Some((INTERNAL_NCM_PLUGIN_ID, "ncm", track_dto)),
            false,
        )
        .await;
    assert_eq!(
        provider_session.original_source,
        Some(LyricSource::Provider)
    );
    assert_eq!(provider_session.lines[0].text, "Provider Fallback Lyric");
    assert_eq!(
        provider_session.lines[0].translation.as_deref(),
        Some("供应商回退歌词")
    );

    // 4. Listening sync: <10s rejected, >=10s accepted, duplicate blocked.
    rt.app()
        .update_settings(|s| s.ncm_listening_sync_enabled = true)
        .unwrap();
    let short_res = rt
        .report_ncm_listening(
            NcmListeningReportInput {
                session_key: "sess-1".into(),
                track_id: "3001".into(),
                source_id: "pl-1".into(),
                source_type: "playlist".into(),
                played_seconds: 5,
                duration_seconds: 180,
                end_action: Some("playend".into()),
                bitrate: Some(999_000),
            },
            8848,
            "Echoes of Hub",
            "Twilight",
            Some("lossless"),
        )
        .await
        .unwrap();
    assert!(!short_res.accepted);

    let ok_res = rt
        .report_ncm_listening(
            NcmListeningReportInput {
                session_key: "sess-1".into(),
                track_id: "3001".into(),
                source_id: "pl-1".into(),
                source_type: "playlist".into(),
                played_seconds: 120,
                duration_seconds: 180,
                end_action: Some("playend".into()),
                bitrate: Some(999_000),
            },
            8848,
            "Echoes of Hub",
            "Twilight",
            Some("lossless"),
        )
        .await
        .unwrap();
    assert!(ok_res.accepted);
    let uploaded = scrobble_parts.lock().clone();
    assert_eq!(uploaded.len(), 2);
    assert!(uploaded[0].ends_with("_plv.ncbl"));
    assert!(uploaded[1].ends_with("_pld.ncbl"));

    let dup_res = rt
        .report_ncm_listening(
            NcmListeningReportInput {
                session_key: "sess-1".into(),
                track_id: "3001".into(),
                source_id: "pl-1".into(),
                source_type: "playlist".into(),
                played_seconds: 120,
                duration_seconds: 180,
                end_action: Some("playend".into()),
                bitrate: Some(999_000),
            },
            8848,
            "Echoes of Hub",
            "Twilight",
            Some("lossless"),
        )
        .await
        .unwrap();
    assert!(!dup_res.accepted);

    rt.shutdown_async().await.unwrap();
    ncm_srv.abort();
}

#[tokio::test]
async fn runtime_declarative_experience_host_commands_and_host_services() {
    let tmp = TempDir::new().unwrap();
    let plugins_dir = tmp.path().join("plugins");
    let ui_dir = plugins_dir.join("com.example.expui");
    fs::create_dir_all(&ui_dir).unwrap();
    fs::write(
        ui_dir.join("plugin.json"),
        json!({
            "id": "com.example.expui",
            "name": "Experience UI Test",
            "version": "1.0.0",
            "description": "Experience + HostServices verification",
            "author": "Test",
            "license": "MIT",
            "type": ["ui"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.20.0" },
            "apiVersion": 4,
            "permissions": ["ui:inject", "player:control", "player:observe", "library:read"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        ui_dir.join("index.js"),
        r#"
module.exports = {
  async activate(ctx) {
    ctx.twilight.ui.onExperienceAction('exp-deck', async (ev) => {
      if (ev.actionId === 'boost-volume') {
        await ctx.twilight.player.setVolume(0.55);
      }
      return { handledAction: ev.actionId };
    });
    ctx.twilight.commands.register('exp.ping', async (tag) => {
      const playlists = await ctx.twilight.library.getPlaylists();
      return { pong: tag, playlistCount: playlists.length };
    });
    await ctx.twilight.ui.pushExperienceSchema('exp-deck', {
      version: 1,
      title: 'Live Deck',
      root: { kind: 'text', value: 'Active' }
    });
    await ctx.twilight.ui.registerOverlayNotification({
      kind: 'info',
      message: 'Deck initialized',
      durationMs: 2500
    });
    ctx.twilight.events.emit('deck:ready', { ok: true });
  }
};
"#,
    )
    .unwrap();

    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.plugins_dir = Some(plugins_dir);
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    upsert_playlist(
        rt.app().db(),
        "pl-test-1",
        "Test Playlist",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[PlaylistItemInput {
            entry_id: None,
            track_id: "t-missing".into(),
            source: "local".into(),
            file_path: String::new(),
            snapshot_json: None,
            added_at: 1_700_000_000_000,
        }],
    )
    .unwrap();

    rt.set_plugin_enabled("com.example.expui", true)
        .await
        .unwrap();
    rt.plugin_manager()
        .ensure_plugin_active("com.example.expui")
        .await
        .unwrap();

    let schemas = rt.experience_host().list_schemas();
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0].experience_id, "exp-deck");
    let notifications = rt.experience_host().drain_notifications();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].notification.message, "Deck initialized");
    let host_events = rt.experience_host().recent_events();
    assert!(host_events.iter().any(|e| e.event == "deck:ready"));

    let action_res = rt
        .dispatch_experience_action(
            "com.example.expui",
            &ExperienceActionEvent {
                experience_id: "exp-deck".into(),
                action_id: "boost-volume".into(),
                bind_key: None,
                value: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(action_res["handledAction"], "boost-volume");
    assert!((rt.app().playback().snapshot().volume - 0.55).abs() < 1e-6);

    let cmd_res = rt
        .invoke_plugin_command("com.example.expui", "exp.ping", &[json!("m3")])
        .await
        .unwrap();
    assert_eq!(cmd_res["pong"], "m3");
    assert_eq!(cmd_res["playlistCount"], 1);

    // Validate PluginManager direct invocation compatibility too.
    assert_eq!(
        PluginManager::list_descriptors(rt.plugin_manager())
            .await
            .len(),
        1
    );
    rt.shutdown_async().await.unwrap();
}

struct MockBridgeSink {
    facts: BridgeReceiverFacts,
}

impl MockBridgeSink {
    fn new() -> Self {
        Self {
            facts: BridgeReceiverFacts {
                sample_rate: 48_000,
                channels: 2,
                wire_format: BridgeWireFormat::Float32Le,
                channel_mask: 0,
                actual_channel_mask: Some(3),
                buffered_frames: 0,
                capacity_frames: 8192,
                prebuffer_frames: 1024,
                consumed_frames: 0,
                underruns: 0,
                started: true,
                failed: false,
                backend: "wasapi".into(),
                device_name: "Hub Mock Receiver".into(),
                actual_sample_rate: 48_000,
                actual_bit_depth: 32,
                actual_channels: 2,
                actual_output_format: "float32".into(),
                exclusive: false,
                clock: Some(BridgeOutputClock {
                    supported: true,
                    valid: true,
                    running: true,
                    source: "wasapi".into(),
                    stream_generation: 1,
                    epoch: 1,
                    position_frames: 48_000,
                    sampled_at_ms: monotonic_ms(),
                    read_at_ms: monotonic_ms(),
                    sample_rate: 48_000,
                    callback_requested_frames: 480,
                }),
                timed_start: Some(BridgeTimedStartFacts {
                    supported: true,
                    state: "prepared".into(),
                    ..BridgeTimedStartFacts::default()
                }),
                adaptive_supported: true,
                adaptive: None,
            },
        }
    }
}

impl BridgeReceiverSink for MockBridgeSink {
    fn open_stream(
        &self,
        _fmt: BridgeAudioFormat,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn start(&self) -> twilight_bridge::BridgeResult<()> {
        Ok(())
    }
    fn write_audio(
        &self,
        _pkt: &BridgeAudioPacket,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn facts(&self) -> BridgeReceiverFacts {
        self.facts.clone()
    }
    fn prepare_timed(&self, _adaptive: bool) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn set_timed_correction(
        &self,
        _ppm: f64,
        _gen: u64,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn arm_timed(
        &self,
        _s: f64,
        _g: u64,
        _m: u64,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn cancel_timed(&self) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts.clone())
    }
    fn end_timed(&self) -> twilight_bridge::BridgeResult<()> {
        Ok(())
    }
    fn flush(&self) {}
}

struct MockSyncMember {
    zone_id: String,
    downstream_delay_ms: f64,
    dsp_delay_ms: f64,
    prepared: Arc<AtomicBool>,
    armed_start_ms: Arc<Mutex<Option<f64>>>,
    paused: Arc<AtomicBool>,
}

impl MockSyncMember {
    fn new(zone_id: &str, downstream_delay_ms: f64, dsp_delay_ms: f64) -> Self {
        Self {
            zone_id: zone_id.to_string(),
            downstream_delay_ms,
            dsp_delay_ms,
            prepared: Arc::new(AtomicBool::new(false)),
            armed_start_ms: Arc::new(Mutex::new(None)),
            paused: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl SyncGroupMemberOutput for MockSyncMember {
    fn zone_id(&self) -> &str {
        &self.zone_id
    }
    fn downstream_delay_ms(&self) -> f64 {
        self.downstream_delay_ms
    }
    fn prepare_timed(
        &self,
        _sample_rate: u32,
        _channels: u32,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let prep = Arc::clone(&self.prepared);
        Box::pin(async move {
            prep.store(true, Ordering::Release);
            Ok(())
        })
    }
    fn observe(
        &self,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<MemberObservation>> {
        let ready = self.prepared.load(Ordering::Acquire);
        let dsp_delay_ms = self.dsp_delay_ms;
        let armed = *self.armed_start_ms.lock();
        Box::pin(async move {
            Ok(MemberObservation {
                ready,
                failed: false,
                error: None,
                dsp_delay_ms,
                sample_rate: 48_000,
                generation: 1,
                presented_media_frames: armed.map(|_| 4_800.0),
                device_start_at_ms: armed,
                output_clock: None,
                effective_ppm: 0.0,
                uncertainty_ms: 0.1,
                timeline: Some(BridgeSourceTimeline {
                    generation: 1,
                    frames: 96_000,
                    sample_rate: 48_000,
                    position_frames: 4_800,
                    transition_frame: 0,
                    transition_serial: 0,
                    entry_id: "track-1".into(),
                    advance_ready: false,
                    epoch: 1,
                }),
            })
        })
    }
    fn arm_timed(
        &self,
        start_at_local_ms: f64,
        _expected_generation: u64,
        _media_frame: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let armed = Arc::clone(&self.armed_start_ms);
        Box::pin(async move {
            *armed.lock() = Some(start_at_local_ms);
            Ok(())
        })
    }
    fn set_timed_correction(
        &self,
        _ppm: f64,
        _expected_generation: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
    fn pause(&self) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let paused = Arc::clone(&self.paused);
        Box::pin(async move {
            paused.store(true, Ordering::Release);
            Ok(())
        })
    }
}

#[tokio::test]
async fn runtime_zones_bridge_sync_group_dlna_and_remote_http_server() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    // Seed library for remote browse & remote commands.
    let wav_path = tmp.path().join("remote-song.wav");
    {
        let mut f = File::create(&wav_path).unwrap();
        f.write_all(&build_wav_bytes(0.4)).unwrap();
    }
    upsert_tracks(
        rt.app().db(),
        &[make_local_track(
            "rem-1",
            "Bridge Test Aria",
            "Remote Artist",
            "Remote LP",
            &wav_path,
        )],
    )
    .unwrap();

    // 1. Bridge Zone switching + TLS pinning + NTP clock ping.
    let bridge_id = RemoteTlsIdentity::generate("Hub Bridge").unwrap();
    let bridge_tok = generate_bridge_token().unwrap();
    let sink = Arc::new(MockBridgeSink::new());
    let mut bridge_srv = BridgeReceiverServer::start(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        bridge_id,
        "Studio Bridge",
        bridge_tok,
        sink,
    )
    .await
    .unwrap();
    let bridge_uri = bridge_srv.uri_for_host("127.0.0.1").to_uri_string();
    let zone = rt
        .switch_to_bridge_zone(&bridge_uri, 48_000, 2)
        .await
        .unwrap();
    match zone {
        ActiveAudioZone::Bridge { capture_device, .. } => assert_eq!(capture_device, "48000/2"),
        other => panic!("expected Bridge zone, got {other:?}"),
    }
    assert!(rt.ping_active_bridge_clock().await.unwrap().is_some());

    // 2. Sync Group persistence + coordinated playback start + PI tick + pause.
    let group_id = "group-00000000-0000-4000-8000-000000000001".to_string();
    rt.zones()
        .save_sync_group(SyncGroupDescriptor {
            id: group_id.clone(),
            name: "Living + Studio".into(),
            members: vec![
                SyncGroupMember {
                    zone_id: "zone-a".into(),
                    downstream_delay_ms: 10.0,
                },
                SyncGroupMember {
                    zone_id: "zone-b".into(),
                    downstream_delay_ms: 25.0,
                },
            ],
            auto_mix_mode: None,
        })
        .unwrap();
    assert_eq!(rt.zones().list_sync_groups().len(), 1);
    let m1 = Arc::new(MockSyncMember::new("zone-a", 10.0, 5.0));
    let m2 = Arc::new(MockSyncMember::new("zone-b", 25.0, 5.0));
    let sync_state = rt
        .switch_to_sync_group(&group_id, vec![m1, m2], 48_000, 0)
        .await
        .unwrap();
    assert_eq!(sync_state.phase, SyncGroupPhase::Playing);
    assert!(
        rt.tick_active_sync_group(monotonic_ms())
            .await
            .unwrap()
            .is_some()
    );
    rt.pause_active_sync_group().await.unwrap();

    // 3. DLNA Cast + command forwarding over loopback SOAP HTTP server.
    let dlna_actions = Arc::new(Mutex::new(Vec::<String>::new()));
    let dlna_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dlna_addr = dlna_listener.local_addr().unwrap();
    let dlna_log = Arc::clone(&dlna_actions);
    let dlna_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = dlna_listener.accept().await else {
                break;
            };
            let log = Arc::clone(&dlna_log);
            tokio::spawn(async move {
                let (_m, _t, hdrs, _body) = read_http_request(&mut sock).await;
                if let Some(sa) = hdrs.get("soapaction") {
                    log.lock().push(sa.clone());
                }
                let ok_xml = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body/></s:Envelope>"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ok_xml.len(),
                    ok_xml
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let dlna_dev = CastDeviceInfo {
        usn: "uuid:dlna-hub-1".into(),
        friendly_name: "Living Room Renderer".into(),
        location: format!("http://{dlna_addr}/desc.xml"),
        manufacturer: "Echo".into(),
        model_name: "HubCast".into(),
        av_transport_url: Some(format!("http://{dlna_addr}/avt")),
        rendering_control_url: Some(format!("http://{dlna_addr}/rc")),
        last_seen_at_ms: 0,
        protocol: CastProtocol::Dlna,
        host: None,
        port: None,
    };
    let cast_zone = rt
        .cast_to_dlna(
            dlna_dev,
            "http://127.0.0.1/media/rem-1.wav",
            "Bridge Test Aria",
            Some("Remote Artist"),
            Some("Remote LP"),
            Some("audio/wav"),
        )
        .await
        .unwrap();
    assert!(matches!(cast_zone, ActiveAudioZone::Dlna { .. }));
    rt.execute_remote_command(PlayerRemoteCommand::SetVolume { volume: 0.42 })
        .await
        .unwrap();
    assert!(
        dlna_actions
            .lock()
            .iter()
            .any(|a| a.contains("SetAVTransportURI"))
    );
    assert!(dlna_actions.lock().iter().any(|a| a.contains("SetVolume")));

    // 4. Switch back to Local zone & start RemoteHttpServer + test PIN auth, browse, command & RPC.
    let local_zone = rt
        .switch_to_local_zone(Some(OutputConfig::default()))
        .await
        .unwrap();
    assert_eq!(local_zone, ActiveAudioZone::Local);

    let remote_addr = rt
        .start_remote_server(RemoteHttpServerConfig {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            server_name: "Hub Test Remote".into(),
            mode: RemoteServerMode::Full,
            tls: None,
            trust_store_path: None,
            static_root: None,
            initial_pin: Some("123456".into()),
        })
        .await
        .unwrap();

    let (pair_status, pair_body) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/pair",
        None,
        Some(&json!({ "pin": "123456" })),
    )
    .await;
    assert_eq!(pair_status, 200);
    let bearer = pair_body["token"].as_str().unwrap().to_string();

    let (browse_status, browse_body) = http_loopback_call(
        remote_addr,
        "GET",
        "/api/browse?view=library&limit=10",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(browse_status, 200);
    assert_eq!(browse_body["total"], 1);
    assert_eq!(browse_body["items"][0]["id"], "rem-1");

    let (cmd_status, _) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/command",
        Some(&bearer),
        Some(&json!({ "action": "playTrack", "id": "rem-1" })),
    )
    .await;
    assert_eq!(cmd_status, 200);
    assert_eq!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .and_then(|w| w.current)
            .map(|c| c.track_id),
        Some("rem-1".into())
    );

    let (rpc_status, rpc_body) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({ "requestId": "rpc-1", "name": "player.getState", "args": [] })),
    )
    .await;
    assert_eq!(rpc_status, 200);
    assert_eq!(rpc_body["trackId"], "rem-1");

    rt.shutdown_async().await.unwrap();
    dlna_srv.abort();
    bridge_srv.shutdown().await;
}
