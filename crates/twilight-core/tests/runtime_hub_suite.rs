use std::collections::HashMap;
#[path="cases/cast_segment.rs"] mod cast_segment;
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
            "permissions":["network"]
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
    let radio_entry = radio_state
        .window
        .as_ref()
        .and_then(|w| w.current.as_ref())
        .expect("radio current entry");
    assert_eq!(radio_entry.track_id, format!("radio:{}", station.id));
    let radio_snap: Value = serde_json::from_str(
        radio_entry
            .snapshot_json
            .as_deref()
            .expect("radio snapshot_json"),
    )
    .unwrap();
    assert_eq!(radio_snap["source"], "radio");
    assert_eq!(radio_snap["streamUrl"], station.url);
    assert_eq!(radio_snap["url"], station.url);
    let radio_tae_item = twilight_core::build_tae_queue_item(rt.app().db(), radio_entry);
    assert_eq!(radio_tae_item.source, station.url);
    let radio_movie = rt
        .playing_movie(radio_entry.clone(), "1080p", "auto", false)
        .await
        .expect("playing_movie must short-circuit cleanly for radio");
    assert!(radio_movie.is_none());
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
        Some(sub.episodes[0].id.as_str())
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
      return { pong: tag, playlistIds: playlists.map(p => p.id).sort() };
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
    assert_eq!(cmd_res["playlistIds"], json!(["pl-test-1", "pl_favorites"]));

    // Validate PluginManager direct invocation compatibility too.
    assert_eq!(
        PluginManager::list_descriptors(rt.plugin_manager())
            .await
            .len(),
        1
    );
    rt.shutdown_async().await.unwrap();
}

#[path="runtime_hub_suite/output_presets.rs"] mod output_presets;
struct MockBridgeSink {
    received:AtomicU64,
    facts: BridgeReceiverFacts,
}

impl MockBridgeSink {
    fn new() -> Self {
        Self {
            received:AtomicU64::new(0),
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
        pkt: &BridgeAudioPacket,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        if pkt.payload.iter().any(|b|*b!=0){self.received.fetch_add(u64::from(pkt.frames),Ordering::Relaxed);}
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
                drained:false,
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
    assert_eq!(browse_body["items"][0]["recordingId"], "rem-1");
    assert!(browse_body["items"][0]["id"].as_str().unwrap().starts_with("remote-view:"));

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

fn silent_wav_bytes(sample_rate: u32, duration_ms: u32) -> Vec<u8> {
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let num_frames = (sample_rate as u64 * duration_ms as u64 / 1000).max(1) as u32;
    let data_bytes = num_frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    out.extend_from_slice(&byte_rate.to_le_bytes());
    let block_align = channels * (bits_per_sample / 8);
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    out.resize(44 + data_bytes as usize, 0u8);
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runtime_m5a_downloads_heart_listening_sync_podcast_and_lazy_search_queue() {
    use twilight_core::hub::provider_downloads::{
        ProviderDownloadQuality, ProviderDownloadStatus,
    };
    use twilight_core::{SongSearchRequest, SongSearchScope};
    use twilight_network::{PodcastEpisode, PodcastSubscription};

    let tmp = TempDir::new().unwrap();
    let wav = silent_wav_bytes(44_100, 1500);
    let wav_len = wav.len() as u64;
    let managed_cache_dir = tmp.path().join("rt").join("cache").join("ncm-cache");
    fs::create_dir_all(&managed_cache_dir).unwrap();
    let managed_wav_path = managed_cache_dir.join("m5a-silent.wav");
    fs::write(&managed_wav_path, &wav).unwrap();
    let managed_wav_json = serde_json::to_string(&managed_wav_path.to_string_lossy()).unwrap();

    // Loopback file server serving silent WAV for download lifecycle tests.
    let dl_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dl_addr = dl_listener.local_addr().unwrap();
    let wav_url = format!("http://127.0.0.1:{}/track.wav", dl_addr.port());
    let wav_clone = wav.clone();
    let dl_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = dl_listener.accept().await else {
                break;
            };
            let body = wav_clone.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    // Install a bundled NCM-compatible provider plugin supporting searchSongs, getPlaybackUrl,
    // fetchToplists, fetchUserLibrary, fetchLikedTracksPage, fetchIntelligenceList, and Downloads.
    let bundled_dir = tmp.path().join("bundled");
    let ncm_dir = bundled_dir.join(INTERNAL_NCM_PLUGIN_ID);
    fs::create_dir_all(&ncm_dir).unwrap();
    fs::write(
        ncm_dir.join("plugin.json"),
        json!({
            "id": INTERNAL_NCM_PLUGIN_ID,
            "name": "M5a Mock NCM Provider",
            "version": "1.0.0",
            "description": "M5a comprehensive integration fixture",
            "author": "Test",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.20.0" },
            "apiVersion": 4,
            "permissions": ["network", "settings", "library:read"]
        })
        .to_string(),
    )
    .unwrap();
    let provider_js = format!(
        r#"
let jobs = new Map();
let seq = 0;
let playbackCalls = 0;
module.exports = {{
  async activate(ctx) {{
    await ctx.twilight.mediaProviders.register({{
      id: "ncm",
      name: "Mock NCM",
      capabilities: ["search", "playbackUrl", "playlist", "library", "login", "download"],
      ui: {{
        icon: "pi pi-cloud",
        streamingSections: [{{ id: "fm", title: "私人漫游", icon: "pi pi-compass", method: "fetchPersonalFm" }}]
      }},
      async checkLogin() {{
        return {{ loggedIn: true, profile: {{ userId: 42, nickname: "M5aListener" }} }};
      }},
      async fetchPersonalFm() {{
        return [{{ id: "ncm:101", ncmSongId: 101, providerId: "ncm", title: "Seed Song", artist: "Artist A", duration: 180 }}];
      }},
      async fetchRecommendPlaylists() {{
        return [{{ id: "rec-1", name: "推荐歌单", trackCount: 2 }}];
      }},
      async fetchToplists() {{
        return [{{ id: "top-1", name: "飙升榜", trackCount: 100 }}];
      }},
      async fetchUserLibrary() {{
        return {{
          profile: {{ userId: 42, nickname: "M5aListener" }},
          likedPlaylist: {{ id: 9001, name: "我喜欢的音乐", trackCount: 2 }},
          playlists: [{{ id: 9001, name: "我喜欢的音乐", owned: true, trackCount: 2 }}]
        }};
      }},
      async fetchLikedTracksPage() {{
        return {{
          tracks: [
            {{ id: "ncm:101", ncmSongId: 101, providerId: "ncm", title: "Seed Song", artist: "Artist A", duration: 180 }},
            {{ id: "ncm:102", ncmSongId: 102, providerId: "ncm", title: "Banned Song", artist: "Artist B", duration: 200 }}
          ],
          total: 2,
          hasMore: false
        }};
      }},
      async fetchIntelligenceList(params) {{
        return [
          {{ id: "ncm:101", ncmSongId: 101, providerId: "ncm", title: "Seed Song", artist: "Artist A", duration: 180 }},
          {{ id: "ncm:102", ncmSongId: 102, providerId: "ncm", title: "Banned Song", artist: "Artist B", duration: 200 }},
          {{ id: "ncm:103", ncmSongId: 103, providerId: "ncm", title: "Heart Rec 1", artist: "Artist C", duration: 210 }}
        ];
      }},
      async searchSongs(query, limit, offset) {{
        return {{
          items: [
            {{ id: "ncm:201", ncmSongId: 201, providerId: "ncm", title: "Search Track 1", artist: "Band One", album: "Alb 1", duration: 180 }},
            {{ id: "ncm:202", ncmSongId: 202, providerId: "ncm", title: "Search Track 2", artist: "Band Two", album: "Alb 2", duration: 190 }},
            {{ id: "ncm:203", ncmSongId: 203, providerId: "ncm", title: "Search Track 3", artist: "Band Three", album: "Alb 3", duration: 200 }}
          ],
          total: 3
        }};
      }},
      async getPlaybackUrl(track) {{
        playbackCalls += 1;
        return {{ streamUrl: {managed_wav_json}, quality: "lossless", playbackCalls }};
      }},
      async createDownload(req) {{
        const id = "job-" + (++seq);
        const hold = req.track.id === "ncm:hold";
        jobs.set(id, {{ status: hold ? "queued" : "ready", cancelled: false }});
        return {{
          jobId: id,
          status: hold ? "queued" : "ready",
          progress: hold ? 0.1 : 0.5,
          requestedQuality: req.quality,
          actualQuality: "lossless",
          fileName: "download-track.wav",
          fileSize: {wav_len}
        }};
      }},
      async getDownloadStatus(jobId) {{
        const st = jobs.get(jobId) || {{ status: "failed" }};
        return {{ jobId, status: st.cancelled ? "cancelled" : st.status, progress: 0.2 }};
      }},
      async getDownloadFile(jobId) {{
        return {{
          url: "{wav_url}",
          fileName: "download-track.wav",
          fileSize: {wav_len},
          actualQuality: "lossless"
        }};
      }},
      async cancelDownload(jobId) {{
        const st = jobs.get(jobId);
        if (st) st.cancelled = true;
        return {{ ok: true }};
      }}
    }});
  }}
}};
"#
    );
    fs::write(ncm_dir.join("index.js"), provider_js).unwrap();

    let engine = Arc::new(twilight_core::tae::Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), Some(engine));
    cfg.bundled_plugins_dir = Some(bundled_dir);
    cfg.allow_loopback_http = true;
    cfg.official_ncm_login_available = false;
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    });
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.app()
        .update_settings(|s| {
            s.software_volume = 0.0;
            s.audio_device_profiles.volume_ceiling = 0.0;
        })
        .unwrap();

    // 1. ncm_toplists accessor (kept intact for F3 OnlineHome)
    let toplists = rt
        .ncm_toplists(true, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(toplists.len(), 1);
    assert_eq!(toplists[0]["name"], "飙升榜");

    // 2. NCM listening sync status toggle
    let st_off = rt.set_ncm_listening_sync_enabled(false).unwrap();
    assert!(!st_off.enabled);
    assert!(!rt.app().settings().snapshot().ncm_listening_sync_enabled);
    let st_on = rt.set_ncm_listening_sync_enabled(true).unwrap();
    assert!(st_on.enabled);
    assert!(rt.app().settings().snapshot().ncm_listening_sync_enabled);
    assert!(rt.ncm_listening_sync_status().enabled);

    // 3. play_podcast_episode: single `podcast:{sub}:{guid}` track_id (NO double prefix) + streamUrl/url
    let sub = PodcastSubscription {
        created_at:None,updated_at:None,
        id: "sub-1".into(),
        title: "Test Pod".into(),
        feed_url: "http://127.0.0.1/feed.xml".into(),
        author: Some("Host".into()),
        description: None,
        image_url: None,
        link: None,
        etag: None,
        last_modified: None,
        allow_insecure_http: true,
        last_refreshed_at: None,
        last_error: None,
        episodes: vec![],
    };
    let ep = PodcastEpisode {
        portable_duration_seconds:None,
        id: twilight_network::build_podcast_track_id("sub-1", "ep-42"),
        guid: "ep-42".into(),
        title: "Ep 42".into(),
        audio_url: wav_url.clone(),
        description: None,
        published_at: None,
        duration_secs: Some(600),
        image_url: None,
        mime_type: Some("audio/wav".into()),
        size_bytes: Some(wav_len),
        progress_secs: 0.0,
        completed: false,
    };
    let pod_state = rt.play_podcast_episode(&sub, &ep, false).await.unwrap();
    let pod_cur = pod_state.window.as_ref().unwrap().current.as_ref().unwrap();
    assert_eq!(pod_cur.track_id, "podcast:sub-1:ep-42");
    assert!(!pod_cur.track_id.contains("podcast:sub-1:podcast:"));
    let pod_snap: Value = serde_json::from_str(pod_cur.snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(pod_snap["streamUrl"], wav_url);
    assert_eq!(pod_snap["url"], wav_url);

    // 4. CoreDownloadsService lifecycle: enqueue -> complete -> add_to_library -> play_downloaded + cancel/retry
    let lib_dir = tmp.path().join("music-lib");
    let dl_dir = tmp.path().join("downloads");
    fs::create_dir_all(&lib_dir).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();
    rt.app()
        .update_settings(|s| {
            s.library_folders = vec![lib_dir.to_string_lossy().into_owned()];
            s.download_folder = dl_dir.to_string_lossy().into_owned();
        })
        .unwrap();

    let created = rt
        .downloads()
        .create(
            "ncm".into(),
            json!({ "id": "ncm:dl1", "title": "Silent Track", "artist": "Silent Artist", "album": "Silent Album" }),
            ProviderDownloadQuality::Lossless,
            None,
        )
        .await
        .unwrap();

    // Wait for background download task to reach Completed.
    let mut completed_task = created.clone();
    for _ in 0..50 {
        completed_task = rt.downloads().get(&created.id).unwrap();
        if completed_task.status == ProviderDownloadStatus::Completed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        completed_task.status,
        ProviderDownloadStatus::Completed,
        "download failed: {:?}",
        completed_task.error
    );
    assert!(completed_task.target_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(!completed_task.added_to_library);

    let copied_path = rt.downloads().add_to_library(&created.id).await.unwrap();
    assert!(copied_path.starts_with(&lib_dir));
    assert!(rt.downloads().get(&created.id).unwrap().added_to_library);

    let dl_play_state = rt.downloads().play_downloaded(&created.id).await.unwrap();
    assert_eq!(
        dl_play_state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some(format!("download:{}", created.id).as_str())
    );

    // Cancel + retry a queued task
    let held = rt
        .downloads()
        .create(
            "ncm".into(),
            json!({ "id": "ncm:hold", "title": "Hold Track", "artist": "Artist" }),
            ProviderDownloadQuality::Aac,
            None,
        )
        .await
        .unwrap();
    rt.downloads().cancel(&held.id).await.unwrap();
    assert_eq!(
        rt.downloads().get(&held.id).unwrap().status,
        ProviderDownloadStatus::Cancelled
    );
    let retried = rt.downloads().retry(&held.id).await.unwrap();
    assert_ne!(retried.id, held.id);
    rt.downloads().cancel(&retried.id).await.unwrap();

    // 5. Heart Mode (`start_heart_mode`: `fetchIntelligenceList` + ban filtering)
    let _ = rt.app().playback().stop();
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    rt.app()
        .db()
        .write(|c| {
            let target_key =
                twilight_core::twilight_db::personal::build_target_key("identity", "recording", "rec-ban-102");
            c.execute(
                "INSERT INTO metadata_identity_links (id, entity_id, kind, revision, target_id, state)
                 VALUES ('link-ban-102', 'ent-ban-102', 'recording', 1, 'rec-ban-102', 'confirmed')",
                [],
            )?;
            c.execute(
                "INSERT INTO metadata_identity_refs (provider, kind, id_type, value, target_id)
                 VALUES ('ncm', 'recording', 'native', '102', 'rec-ban-102')",
                [],
            )?;
            c.execute(
                "INSERT INTO personal_preference_values (target_key, state, revision, updated_at)
                 VALUES (?1, 'ban', 1, 1)",
                [target_key],
            )?;
            Ok(())
        })
        .unwrap();
    let heart_state = rt
        .start_heart_mode(Some("ncm".into()), Some("101".into()), Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let heart_win = heart_state.window.expect("heart queue window");
    assert_eq!(heart_win.queue.total, 2, "banned track 102 must be excluded from Heart Mode queue");
    let heart_ids: Vec<String> = rt
        .app()
        .db()
        .read(|c| {
            let mut st = c.prepare("SELECT track_id FROM queue_entries WHERE queue_id=?1 ORDER BY position")?;
            let rows = st.query_map([&heart_win.queue.id], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    assert!(heart_ids.iter().any(|id| id.contains("101")), "{heart_ids:?}");
    assert!(heart_ids.iter().any(|id| id.contains("103")), "{heart_ids:?}");
    assert!(
        !heart_ids.iter().any(|id| id.contains("102")),
        "banned track 102 should be excluded from Heart Mode queue: {heart_ids:?}"
    );

    // 6. music_search: full-page queue + lazy `nativeProviderAudio` on non-active items
    let _ = rt.app().playback().stop();
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let search_page = Arc::new(
        rt.search_songs_scoped(
            SongSearchRequest {
                query: "Search".into(),
                limit: 10,
                offset: 0,
                local_only: false,
            },
            SongSearchScope::Provider("ncm".into()),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap(),
    );
    assert_eq!(search_page.items.len(), 3);
    let first_key = twilight_core::SongSearchPage::row_key(&search_page.items[0].track).unwrap();
    let search_state = rt
        .play_search_page_track(search_page, &first_key, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let sw = search_state.window.expect("search queue window");
    assert_eq!(sw.queue.total, 3, "non-local search must queue the whole page");
    let second_snap_raw = sw
        .next
        .as_ref()
        .expect("next search queue item")
        .snapshot_json
        .as_deref()
        .expect("next item snapshot_json");
    let lazy_snap: Value = serde_json::from_str(second_snap_raw).unwrap();
    assert!(
        lazy_snap.get("nativeProviderAudio").is_some(),
        "non-active search queue items should use lazy nativeProviderAudio instead of eager streamUrl"
    );

    rt.shutdown_async().await.unwrap();
    dl_srv.abort();
}

async fn http_loopback_raw_call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    bearer_token: Option<&str>,
    origin: Option<&str>,
) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(tok) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if let Some(org) = origin {
        req.push_str(&format!("Origin: {org}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let hdr_text = String::from_utf8_lossy(&raw[..split]).to_string();
    let status = hdr_text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body = if split + 4 <= raw.len() {
        String::from_utf8_lossy(&raw[split + 4..]).to_string()
    } else {
        String::new()
    };
    (status, hdr_text, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runtime_m5b_zones_sync_groups_bridge_host_and_remote_protocol_parity() {
    use twilight_core::hub::{
        GroupAutoMixMode, SyncGroupCreateMember, SyncGroupCreateRequest, ZoneDspPatch,
        ZoneHandoffRequest, ZoneTransportCommand, resolve_default_remote_static_root,
    };

    let tmp = TempDir::new().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.zone_receiver_factory=Some(Arc::new(|_|Ok(zone_receiver_fixture::MemoryReceiver::new(true))));
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    // Seed silent all-zero WAV library tracks + 1 local playlist.
    let wav1 = tmp.path().join("m5b-silent-1.wav");
    let wav2 = tmp.path().join("m5b-silent-2.wav");
    fs::write(&wav1, silent_wav_bytes(44_100, 1200)).unwrap();
    fs::write(&wav2, silent_wav_bytes(48_000, 1400)).unwrap();
    let tracks = vec![
        make_local_track("m5b-1", "Silent Horizon", "Echo Lab", "M5b Vol 1", &wav1),
        make_local_track("m5b-2", "Nocturne Zero", "Echo Lab", "M5b Vol 1", &wav2),
    ];
    upsert_tracks(rt.app().db(), &tracks).unwrap();
    let stored_tracks: Vec<_> = ["m5b-1", "m5b-2"]
        .into_iter()
        .map(|id| twilight_db::library::get_track_by_id(rt.app().db(), id).unwrap().unwrap())
        .collect();
    let (playlist_id, added_cnt) = twilight_db::personal::append_tracks_to_manual_playlist(
        rt.app().db(),
        None,
        "深夜清单",
        &stored_tracks,
    )
    .unwrap();
    assert_eq!(added_cnt, 2);

    // 1. Extended Bridge Host: PCM / DoP / DSD formats, rates, channels 1/2/6/8, real TLS host.
    let host_dop = rt.set_bridge_host_format("dop-int24-le").await.unwrap();
    assert_eq!(host_dop.wire_format, "dop-int24-le");
    assert_eq!(host_dop.sample_rate_hz, 176_400);
    let host_dsd = rt.set_bridge_host_format("dsd-int8-lsb1").await.unwrap();
    assert_eq!(host_dsd.wire_format, "dsd-int8-lsb1");
    assert_eq!(host_dsd.sample_rate_hz, 2_822_400);
    let host_ch = rt.set_bridge_host_channels(6).await.unwrap();
    assert_eq!(host_ch.channels, 6);
    rt.set_bridge_host_format("float32-le").await.unwrap();
    rt.set_bridge_host_rate(48_000).await.unwrap();
    rt.set_bridge_host_channels(2).await.unwrap();

    let host_on = rt.toggle_bridge_host(true).await.unwrap();
    assert!(host_on.supported);
    assert!(host_on.hosting);
    let inv_uri = host_on
        .invitation_uri
        .clone()
        .expect("live bridge invitation URI");
    assert!(inv_uri.starts_with("twilight-bridge://"));

    // 2. Multi-Zone CRUD + create-then-connect fallback + cap 4 + real signal path.
    let z_study = rt.create_zone("书房", Some(&inv_uri)).await.unwrap();
    assert!(
        z_study.connect_error.is_none(),
        "loopback bridge connect should succeed: {:?}",
        z_study.connect_error
    );
    // Duplicate name blocked
    assert!(rt.create_zone("书房", None).await.is_err());

    // Create-then-connect fallback: unreachable port creates zone AND returns connect_error
    let bad_uri = "twilight-bridge://127.0.0.1:1?token=0123456789abcdef0123456789abcdef0123456789abcdef&fp=c47e19b0aabbccddeeff00112233445566778899aabbccddeeff001122335f31";
    let z_living = rt.create_zone("客厅", Some(bad_uri)).await.unwrap();
    assert!(
        z_living.connect_error.is_some(),
        "unreachable bridge must surface connect_error while retaining created zone"
    );

    // Fill cap to 4 (`local` + 书房 + 客厅 + 卧室 = 4), verify 5th rejected
    let z_bedroom = rt.create_zone("卧室", None).await.unwrap();
    assert!(rt.create_zone("厨房", None).await.is_err());
    rt.remove_zone(&z_bedroom.zone_id).await.unwrap();

    // Connect 客厅 to live loopback Bridge Host
    let living_connected = rt.connect_zone(&z_living.zone_id, &inv_uri).await.unwrap();
    assert!(living_connected.connected);
    assert!(living_connected.adaptive_supported);
    assert!(!living_connected.signal_path.nodes.is_empty());
    assert_ne!(living_connected.signal_path.verdict_label, "转换状态未知");

    // B3: Unbridged local zone MUST report adaptive_supported == false & peer_uri_configured == false
    let zones_snap = rt.list_zones().await;
    let local_snap = zones_snap
        .zones
        .iter()
        .find(|z| z.id == "local")
        .expect("local zone snapshot");
    assert!(
        !local_snap.peer_uri_configured,
        "unbridged local zone must have peer_uri_configured == false"
    );
    assert!(
        !local_snap.adaptive_supported,
        "unbridged local zone must have adaptive_supported == false"
    );

    // B1 Security: zones-sessions.json on disk MUST NEVER contain Bridge bearer tokens or peerUri
    let zones_sessions_path = rt.app().paths().data_dir.join("zones-sessions.json");
    let zones_sessions_raw =
        fs::read_to_string(&zones_sessions_path).expect("zones-sessions.json persisted");
    assert!(zones_sessions_raw.contains("书房"));
    assert!(zones_sessions_raw.contains("\"peerConfigured\": true"));
    assert!(
        !zones_sessions_raw.contains("token="),
        "zones-sessions.json leaked token= substring: {zones_sessions_raw}"
    );
    assert!(
        !zones_sessions_raw.contains("peerUri"),
        "zones-sessions.json serialized legacy peerUri field: {zones_sessions_raw}"
    );
    let bridge_secret_token = inv_uri
        .split("token=")
        .nth(1)
        .and_then(|rest| rest.split('&').next())
        .expect("bridge invitation token");
    assert!(
        !zones_sessions_raw.contains(bridge_secret_token),
        "zones-sessions.json leaked plaintext bridge bearer token"
    );

    // B1 Legacy migration: deserializing a legacy peerUri record sets peer_configured and strips secret on re-save
    let legacy_path = tmp.path().join("legacy-zones-sessions.json");
    fs::write(
        &legacy_path,
        r#"{
          "version": 1,
          "revision": 2,
          "selectedZoneId": "local",
          "selectedGroupId": null,
          "zones": [
            {
              "id": "zone-legacy",
              "name": "旧书房",
              "revision": 1,
              "peerUri": "twilight-bridge://127.0.0.1:49999?token=legacysecrettoken123456&fp=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }
          ]
        }"#,
    )
    .unwrap();
    let migrated = twilight_core::hub::ZoneSessionsStore::load_or_default(&legacy_path);
    assert_eq!(migrated.zones.len(), 1);
    assert!(migrated.zones[0].peer_configured);
    let resaved_path = tmp.path().join("resaved-zones-sessions.json");
    migrated.save_atomic(&resaved_path).unwrap();
    let resaved_raw = fs::read_to_string(&resaved_path).unwrap();
    assert!(!resaved_raw.contains("peerUri"));
    assert!(!resaved_raw.contains("token="));
    assert!(!resaved_raw.contains("legacysecrettoken123456"));

    // 3. Zone queue loading + DSP update + Handoff (replace guard + copy queue + pause source)
    let loaded = rt
        .zone_load_queue_from_query(&z_study.zone_id, "")
        .await
        .unwrap();
    assert_eq!(loaded, 2);
    let dsp = rt
        .zone_dsp_update(
            &z_study.zone_id,
            ZoneDspPatch {
                eq_enabled: Some(true),
                eq_preamp_db: Some(2.5),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(dsp.eq_enabled);
    assert!((dsp.eq_preamp_db - 2.5).abs() < 0.01);
    let study_path = rt.zone_signal_path(&z_study.zone_id).await.unwrap();
    assert!(!study_path.nodes.is_empty());
    assert!(
        study_path
            .nodes
            .iter()
            .any(|n| n.id == "dsp" && n.stage_id == "core" && n.tone == twilight_core::hub::ZoneSignalTone::Idle)
    );
    assert_ne!(study_path.verdict_label, "转换状态未知");

    rt.handoff_zone(ZoneHandoffRequest {
        source_zone_id: z_study.zone_id.clone(),
        target_zone_id: z_living.zone_id.clone(),
        replace_existing: false,
        resume_playback: false,
    })
    .await
    .unwrap();
    // Second handoff into non-empty target without replace_existing MUST fail
    assert!(
        rt.handoff_zone(ZoneHandoffRequest {
            source_zone_id: z_study.zone_id.clone(),
            target_zone_id: z_living.zone_id.clone(),
            replace_existing: false,
            resume_playback: false,
        })
        .await
        .is_err()
    );
    // With replace_existing: true it succeeds
    rt.handoff_zone(ZoneHandoffRequest {
        source_zone_id: z_study.zone_id.clone(),
        target_zone_id: z_living.zone_id.clone(),
        replace_existing: true,
        resume_playback: false,
    })
    .await
    .unwrap();

    // 4. SyncGroup orchestration + persistence + 3-mode AutoMix + per-member signal path + dissolve
    let group = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "双房同步".into(),
            members: vec![
                SyncGroupCreateMember {
                    zone_id: z_study.zone_id.clone(),
                    downstream_delay_ms: 0.0,
                },
                SyncGroupCreateMember {
                    zone_id: z_living.zone_id.clone(),
                    downstream_delay_ms: 35.0,
                },
            ],
            source_zone_id: z_living.zone_id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(group.members.len(), 2);
    assert_eq!(group.queue_total, 2);

    // Verify persisted audio-sync-groups.json contains the group + downstream delay
    let groups_file = rt.app().paths().data_dir.join("audio-sync-groups.json");
    let groups_raw = fs::read_to_string(&groups_file).expect("audio-sync-groups.json persisted");
    assert!(groups_raw.contains("双房同步"));
    assert!(groups_raw.contains("35"));

    // Verify 3-mode AutoMix (`off` -> `natural` -> `dj` -> `off`)
    let g_nat = rt
        .set_group_automix(&group.id, GroupAutoMixMode::Natural)
        .await
        .unwrap();
    assert_eq!(g_nat.automix_mode, GroupAutoMixMode::Natural);
    let g_dj = rt
        .set_group_automix(&group.id, GroupAutoMixMode::Dj)
        .await
        .unwrap();
    assert_eq!(g_dj.automix_mode, GroupAutoMixMode::Dj);

    // Per-member trim, transport & signal path
    rt.set_zone_volume_trim(&z_living.zone_id, -3.5)
        .await
        .unwrap();
    rt.group_transport(&group.id, ZoneTransportCommand::SetVolume(0.4))
        .await
        .unwrap();
    let grp_sig = rt
        .group_signal_path(&group.id, Some(&z_living.zone_id))
        .await
        .unwrap();
    assert!(!grp_sig.nodes.is_empty());
    assert_ne!(grp_sig.verdict_label, "转换状态未知");

    // Removing a grouped zone MUST be blocked
    assert!(rt.remove_zone(&z_study.zone_id).await.is_err());

    // Dissolve group
    rt.dissolve_sync_group(&group.id).await.unwrap();
    assert!(rt.list_sync_groups_detailed().await.is_empty());

    // 5. F21 LAN Remote Web App static assets + MediaOnly->Full upgrade + exact browse/RPC/error contracts
    let static_root = resolve_default_remote_static_root()
        .expect("workspace resources/remote directory must resolve");
    assert!(static_root.join("index.html").is_file());
    assert!(static_root.join("remote.js").is_file());
    assert!(static_root.join("remote.css").is_file());

    // Start in MediaOnly mode (even without TLS), then upgrade via set_desktop_remote_enabled(true)
    // and verify TLS `approval-v2` is strictly preserved (never downgraded to plaintext `approval-v1`).
    let _media_addr = rt
        .start_remote_server(RemoteHttpServerConfig {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            server_name: "M5b Remote".into(),
            mode: RemoteServerMode::MediaOnly,
            tls: None,
            trust_store_path: None,
            static_root: Some(static_root),
            initial_pin: Some("654321".into()),
        })
        .await
        .unwrap();
    rt.set_desktop_remote_enabled(true)
        .await
        .expect("MediaOnly -> Full upgrade with TLS preservation must succeed");
    let snap = rt
        .remote_listener_snapshot()
        .await
        .expect("remote snapshot after upgrade");
    assert!(snap.full_control);
    let remote_tls_fp = snap
        .tls_fingerprint
        .clone()
        .expect("MediaOnly -> Full upgrade must preserve desktop TLS identity");
    let remote_addr = snap.address;
    let pin = snap.pin.clone();

    // Static web app routes + headers + CORS
    let (s_idx, h_idx, b_idx) =
        http_loopback_raw_call(remote_addr, "GET", "/", None, Some("http://127.0.0.1")).await;
    assert_eq!(s_idx, 200);
    assert!(h_idx.to_ascii_lowercase().contains("text/html"));
    assert!(h_idx.to_ascii_lowercase().contains("no-cache"));
    assert!(h_idx.to_ascii_lowercase().contains("access-control-allow-origin"));
    assert!(b_idx.contains("remote.js"));

    let (s_js, h_js, b_js) = http_loopback_raw_call(remote_addr, "GET", "/remote.js", None, None).await;
    assert_eq!(s_js, 200);
    assert!(h_js.to_ascii_lowercase().contains("application/javascript"));
    assert!(b_js.contains("too_many_pair_attempts"));

    let (s_css, h_css, b_css) =
        http_loopback_raw_call(remote_addr, "GET", "/remote.css", None, None).await;
    assert_eq!(s_css, 200);
    assert!(h_css.to_ascii_lowercase().contains("text/css"));
    assert!(!b_css.is_empty());

    // GET /api/status completeness + B5 TLS approval-v2 verification
    let (st_code, st_json) = http_loopback_call(remote_addr, "GET", "/api/status", None, None).await;
    assert_eq!(st_code, 200);
    assert_eq!(st_json["tls"], true, "MediaOnly->Full must preserve TLS: {st_json}");
    assert_eq!(
        st_json["pairingMode"], "approval-v2",
        "MediaOnly->Full must preserve approval-v2: {st_json}"
    );
    assert_eq!(st_json["protocolVersion"], 1);
    assert_eq!(st_json["coreBridgeVersion"], 1);
    assert_eq!(st_json["zones"], true);
    assert!(st_json["capabilities"]["queries"].is_array());
    assert!(st_json["capabilities"]["commands"].is_array());

    // Pair with PIN
    let (pair_code, pair_json) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/pair",
        None,
        Some(&json!({ "pin": pin })),
    )
    .await;
    assert_eq!(pair_code, 200);
    let bearer = pair_json["token"].as_str().unwrap().to_string();

    // Play a track so queue is populated
    let (play_code, _) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/command",
        Some(&bearer),
        Some(&json!({ "action": "playTrack", "id": "m5b-1" })),
    )
    .await;
    assert_eq!(play_code, 200);

    // playMode "single" & "loop" round-trip (exact remote.js wire format: setPlayMode)
    let (pm_code, _) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/command",
        Some(&bearer),
        Some(&json!({ "action": "setPlayMode", "mode": "single" })),
    )
    .await;
    assert_eq!(pm_code, 200);
    let (state_code, state_json) =
        http_loopback_call(remote_addr, "GET", "/api/state", Some(&bearer), None).await;
    assert_eq!(state_code, 200);
    assert_eq!(state_json["playMode"], "single");

    // CAS queue revision mismatch returns HTTP 409 { "error": "queue_changed" } (never drops socket)
    let (cas_code, cas_json) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/command",
        Some(&bearer),
        Some(&json!({ "action": "jumpQueue", "index": 0, "revision": 999_999 })),
    )
    .await;
    assert_eq!(cas_code, 409, "stale queueRevision must return 409: {cas_json}");
    assert_eq!(cas_json["error"], "queue_changed");

    // Exact /api/browse schemas for library, playlists (list + detail), and queue
    let (lib_code, lib_json) = http_loopback_call(
        remote_addr,
        "GET",
        "/api/browse?view=library&offset=0&limit=10",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(lib_code, 200);
    assert_eq!(lib_json["total"], 2);
    assert_eq!(lib_json["offset"], 0);
    assert_eq!(lib_json["limit"], 10);
    assert!(lib_json["items"][0]["id"].is_string());
    assert!(lib_json["items"][0]["duration"].is_number());

    let (pl_code, pl_json) = http_loopback_call(
        remote_addr,
        "GET",
        "/api/browse?view=playlists&offset=0&limit=10",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(pl_code, 200);
    let pl_items = pl_json["items"].as_array().unwrap();
    let created_pl = pl_items
        .iter()
        .find(|p| p["playlistId"] == playlist_id)
        .expect("created playlist present in browse");
    assert_eq!(created_pl["title"], "深夜清单");
    assert_eq!(created_pl["trackCount"], 2);

    let pl_detail_url = format!(
        "/api/browse?view=playlists&playlistId={}&offset=0&limit=10",
        playlist_id
    );
    let (pld_code, pld_json) =
        http_loopback_call(remote_addr, "GET", &pl_detail_url, Some(&bearer), None).await;
    assert_eq!(pld_code, 200);
    assert_eq!(pld_json["playlistId"], playlist_id);
    assert_eq!(pld_json["total"], 2);

    let (q_code, q_json) = http_loopback_call(
        remote_addr,
        "GET",
        "/api/browse?view=queue&offset=0&limit=10",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(q_code, 200);
    assert!(q_json["revision"].is_number());
    assert!(q_json["items"][0]["index"].is_number());
    assert!(q_json["items"][0]["id"].is_string());

    // Canonical /api/core/rpc Electron envelopes
    let (rpc1_code, rpc1_json) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({ "requestId": "req-snap", "name": "core.getSnapshot", "args": [] })),
    )
    .await;
    assert_eq!(rpc1_code, 200);
    assert_eq!(rpc1_json["ok"], true);
    assert_eq!(rpc1_json["requestId"], "req-snap");
    assert!(rpc1_json["result"]["zones"]["zones"].is_array());
    assert!(rpc1_json["result"]["groups"].is_array());

    let (rpc2_code, rpc2_json) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({ "requestId": "req-zl", "name": "zones.list", "args": [] })),
    )
    .await;
    assert_eq!(rpc2_code, 200);
    assert_eq!(rpc2_json["ok"], true);
    assert!(rpc2_json["result"]["zones"].as_array().unwrap().len() >= 3);

    // B4: Advertised `zones.queue.page` works on both local and non-local Bridge zones
    let (rpc_zq_local_code, rpc_zq_local) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({
            "requestId": "req-zqp-local",
            "name": "zones.queue.page",
            "params": { "zoneId": "local", "offset": 0, "limit": 10 }
        })),
    )
    .await;
    assert_eq!(rpc_zq_local_code, 200);
    assert_eq!(rpc_zq_local["ok"], true);
    assert_eq!(rpc_zq_local["result"]["offset"], 0);
    assert_eq!(rpc_zq_local["result"]["limit"], 10);
    assert!(rpc_zq_local["result"]["total"].as_u64().unwrap() >= 1);
    assert!(rpc_zq_local["result"]["revision"].is_number());
    assert!(rpc_zq_local["result"]["index"].is_number());
    assert!(rpc_zq_local["result"]["items"].is_array());

    let (rpc_zq_study_code, rpc_zq_study) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({
            "requestId": "req-zqp-study",
            "name": "zones.queue.page",
            "params": { "zoneId": z_study.zone_id, "offset": 0, "limit": 1 }
        })),
    )
    .await;
    assert_eq!(rpc_zq_study_code, 200);
    assert_eq!(rpc_zq_study["ok"], true);
    assert_eq!(rpc_zq_study["result"]["offset"], 0);
    assert_eq!(rpc_zq_study["result"]["limit"], 1);
    assert_eq!(rpc_zq_study["result"]["total"], 2);
    assert!(rpc_zq_study["result"]["revision"].is_number());
    assert!(rpc_zq_study["result"]["index"].is_number());
    assert_eq!(rpc_zq_study["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(rpc_zq_study["result"]["items"][0]["id"], "m5b-2");

    let (rpc_zq_study_p2_code, rpc_zq_study_p2) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({
            "requestId": "req-zqp-study-p2",
            "name": "zones.queue.page",
            "params": { "zoneId": z_study.zone_id, "offset": 1, "limit": 1 }
        })),
    )
    .await;
    assert_eq!(rpc_zq_study_p2_code, 200);
    assert_eq!(rpc_zq_study_p2["ok"], true);
    assert_eq!(rpc_zq_study_p2["result"]["offset"], 1);
    assert_eq!(rpc_zq_study_p2["result"]["items"][0]["id"], "m5b-1");

    // B4: Advertised `providers.session` MUST fail on plaintext HTTP (`401 tls_required`)
    // and succeed over TLS with sanitized `{ providers: [{ id, name, loggedIn }] }` (ZERO cookies/tokens)
    let (prov_plain_code, prov_plain_json) = http_loopback_call(
        remote_addr,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({ "requestId": "req-prov-plain", "name": "providers.session", "params": {} })),
    )
    .await;
    assert_eq!(
        prov_plain_code, 401,
        "plaintext providers.session must be rejected with 401: {prov_plain_json}"
    );
    assert_eq!(prov_plain_json["error"], "tls_required");

    let (prov_tls_code, prov_tls_json) = twilight_bridge::remote::tls_json_call(
        remote_addr,
        &remote_tls_fp,
        "POST",
        "/api/core/rpc",
        Some(&bearer),
        Some(&json!({ "requestId": "req-prov-tls", "name": "providers.session", "params": {} })),
    )
    .await
    .unwrap();
    assert_eq!(
        prov_tls_code, 200,
        "TLS providers.session must succeed: {prov_tls_json}"
    );
    assert_eq!(prov_tls_json["ok"], true);
    assert_eq!(prov_tls_json["requestId"], "req-prov-tls");
    assert!(prov_tls_json["result"]["providers"].is_array());
    let prov_raw = prov_tls_json.to_string().to_ascii_lowercase();
    assert!(!prov_raw.contains("cookie"));
    assert!(!prov_raw.contains("token"));

    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn runtime_m5c_plugins_lifecycle_unified_sandbox_clipboard_settings_and_rhine() {
    use twilight_core::hub::hub_plugins::{OpenedPluginExperience, RhineMetadataQueryKind};

    let tmp = TempDir::new().unwrap();
    let bundled_dir = tmp.path().join("bundled");
    copy_dir_recursive(
        &workspace_root().join("resources/plugins/ncm-provider"),
        &bundled_dir.join("ncm-provider"),
    );

    // Prepare unpacked dev UI plugin exercising unified single-instance QuickJS runtime.
    let dev_src = tmp.path().join("dev-ui-plugin");
    fs::create_dir_all(&dev_src).unwrap();
    let manifest = json!({
        "id": "com.example.m5c.hubprobe",
        "name": "M5c Hub Probe",
        "version": "1.0.0",
        "description": "Verifies unified QuickJS runtime, clipboard, settings, logs, and experiences",
        "author": "Twilight Echo Test",
        "license": "MIT",
        "type": ["ui", "tool"],
        "main": "index.js",
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": [
            "ui:inject",
            "clipboard",
            "app:settings",
            "library:read",
            "settings"
        ],
        "contributes": {
            "settings": {
                "properties": {
                    "label": { "type": "string", "title": "Label", "default": "alpha" },
                    "apiSecret": { "type": "secret", "title": "API Secret" }
                }
            }
        }
    });
    fs::write(
        dev_src.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        dev_src.join("index.js"),
        r#"
let activateCount = 0;
let clickCount = 0;

function buildSchema() {
  return {
    version: 1,
    title: "Hub Probe Experience",
    state: { clicks: clickCount, activateCount: activateCount },
    root: {
      kind: "column",
      children: [
        { kind: "text", value: "Clicks: " + clickCount },
        { kind: "button", label: "Bump", actionId: "bump" }
      ]
    }
  };
}

export async function activate(context) {
  activateCount += 1;
  context.logger.info("hubprobe-activate-" + activateCount);
  twilight.ui.register({
    id: "hubprobe-sidebar",
    kind: "sidebarPage",
    title: "Hub Probe Page",
    command: "hubprobe.status"
  });
  twilight.ui.register({
    id: "hubprobe-tb",
    kind: "titleBarButton",
    title: "Hub Probe TB",
    command: "hubprobe.status"
  });
  await twilight.overlay.configure({ width: 340 });
  await twilight.overlay.show({ mode: "compact" });
  await twilight.clipboard.writeText("hubprobe-clip-v1");
  const clipBack = await twilight.clipboard.readText();
  context.logger.info("hubprobe-clip=" + clipBack);
  await twilight.ui.pushExperienceSchema("probe-exp", buildSchema());
  twilight.ui.onExperienceAction(async (ev) => {
    if (ev.actionId === "bump") {
      clickCount += 1;
      await twilight.ui.pushExperienceSchema("probe-exp", buildSchema());
      return { clicks: clickCount, activateCount: activateCount };
    }
    return { ok: true };
  });
  twilight.ui.onCommand("hubprobe.status", async () => {
    const clip = await twilight.clipboard.readText();
    return { activateCount: activateCount, clicks: clickCount, clip: clip };
  });
}

export async function deactivate(context) {
  context.logger.info("hubprobe-deactivate-clean");
}
"#,
    )
    .unwrap();

    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.bundled_plugins_dir = Some(bundled_dir);
    cfg.allow_loopback_http = true;
    cfg.official_ncm_login_available = false;

    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    // Seed 1 silent local track so Rhine Lab metadata lookup finds real catalog rows.
    let wav_path = tmp.path().join("silent-rhine.wav");
    fs::write(&wav_path, build_wav_bytes(0.4)).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[make_local_track(
            "rhine-trk-1",
            "Control's Wishes",
            "Rhine Lab Ensemble",
            "Lone Trail OST",
            &wav_path,
        )],
    )
    .unwrap();

    // 1. Preview & install dev directory -> activates immediately via unified runtime.
    let preview = rt.preview_dev_dir_install(&dev_src).await.unwrap();
    assert_eq!(preview.plugin_id, "com.example.m5c.hubprobe");
    rt.install_dev_directory_confirmed(&dev_src, true)
        .await
        .unwrap();

    // 2. Verify detailed listing includes bundled NCM + new dev plugin + UI contributions.
    let detailed = rt.list_installed_plugins_detailed().await;
    assert!(
        detailed
            .iter()
            .any(|p| p.descriptor.manifest.id == INTERNAL_NCM_PLUGIN_ID && p.descriptor.built_in),
        "bundled NCM must appear in installed plugins"
    );
    let probe = detailed
        .iter()
        .find(|p| p.descriptor.manifest.id == "com.example.m5c.hubprobe")
        .expect("dev plugin must appear in detailed listing");
    assert!(probe.ui_contributions.len() >= 2);

    // 3. Verify unified single SandboxedPluginInstance (activateCount == 1 across experience + command!).
    let opened = rt
        .open_plugin_experience("com.example.m5c.hubprobe")
        .await
        .unwrap();
    match opened {
        OpenedPluginExperience::Declarative {
            experience_id,
            schema,
            ..
        } => {
            assert_eq!(experience_id, "probe-exp");
            assert_eq!(schema.state.get("activateCount"), Some(&json!(1)));
        }
        other => panic!("expected Declarative experience, got {other:?}"),
    }

    let action_res = rt
        .dispatch_experience_action(
            "com.example.m5c.hubprobe",
            &ExperienceActionEvent {
                experience_id: "probe-exp".into(),
                action_id: "bump".into(),
                bind_key: None,
                value: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(action_res["clicks"], 1);
    assert_eq!(
        action_res["activateCount"], 1,
        "unified runtime must NOT spawn a duplicate QuickJS instance"
    );

    let cmd_res = rt
        .invoke_plugin_command("com.example.m5c.hubprobe", "hubprobe.status", &[])
        .await
        .unwrap();
    assert_eq!(cmd_res["activateCount"], 1);
    assert_eq!(cmd_res["clicks"], 1);

    // 4. Settings schema + DPAPI/encrypted secret roundtrip.
    let (schema, defaults) = rt
        .get_plugin_settings_schema_and_values("com.example.m5c.hubprobe")
        .await
        .unwrap();
    assert_eq!(schema.len(), 2);
    assert_eq!(defaults.get("label"), Some(&json!("alpha")));
    let mut patch = serde_json::Map::new();
    patch.insert("label".into(), json!("beta"));
    patch.insert("apiSecret".into(), json!("top-secret-token-42"));
    rt.save_plugin_settings_values("com.example.m5c.hubprobe", patch)
        .await
        .unwrap();
    let (_, reloaded) = rt
        .get_plugin_settings_schema_and_values("com.example.m5c.hubprobe")
        .await
        .unwrap();
    assert_eq!(reloaded.get("label"), Some(&json!("beta")));
    assert_eq!(reloaded.get("apiSecret"), Some(&json!("top-secret-token-42")));

    // 5. Disable -> invokes deactivate(), persists state, flushes disk log, clears UI contributions & schemas.
    let disabled = rt
        .set_plugin_enabled_and_sync("com.example.m5c.hubprobe", false)
        .await
        .unwrap();
    assert!(!disabled.enabled);
    assert!(
        !rt.experience_host()
            .list_schemas()
            .iter()
            .any(|s| s.plugin_id == "com.example.m5c.hubprobe"),
        "disabling a plugin must purge stale experience schemas"
    );
    let disabled_open_err = rt
        .open_plugin_experience("com.example.m5c.hubprobe")
        .await
        .expect_err("opening experience of disabled plugin must return explicit error");
    assert!(
        disabled_open_err.to_string().contains("停用"),
        "unexpected disabled experience error: {disabled_open_err}"
    );
    let (_log_path, log_text) = rt
        .read_plugin_logs("com.example.m5c.hubprobe", None)
        .await
        .unwrap();
    assert!(log_text.contains("hubprobe-activate-1"));
    assert!(log_text.contains("hubprobe-deactivate-clean"));

    // 6. Bundled marketplace index loads cleanly with all 11 official entries compatible (not Incompatible).
    let mkt = rt.load_plugin_market_cached_or_bundled().await.unwrap();
    assert!(mkt.entries.len() >= 11);
    assert!(
        mkt.entries.iter().all(|e| {
            e.install_state
                != Some(twilight_plugins::types::TwilightPluginIndexInstallState::Incompatible)
        }),
        "all 11 official marketplace entries must be compatible with host 2.0.3: {:?}",
        mkt.entries
            .iter()
            .map(|e| (&e.manifest.id, &e.manifest.engines.twilight_echo, e.install_state))
            .collect::<Vec<_>>()
    );

    // 7. Rhine Lab metadata query returns structured local catalog results for real tracks,
    //    and never fabricates matched flags for synthetic "Unknown Album" / "Unknown Artist".
    let rhine_meta = rt
        .query_rhine_archive_metadata(
            RhineMetadataQueryKind::All,
            "Lone Trail OST",
            "Rhine Lab Ensemble",
            "",
        )
        .await
        .unwrap();
    assert!(rhine_meta.mb_matched);
    assert!(!rhine_meta.qq_matched, "no real QQ provider credits exist in DB");
    assert!(rhine_meta.description.is_some());
    assert!(!rhine_meta.credits.is_empty());

    let rhine_unknown = rt
        .query_rhine_archive_metadata(
            RhineMetadataQueryKind::All,
            "Unknown Album",
            "Unknown Artist",
            "",
        )
        .await
        .unwrap();
    assert!(!rhine_unknown.mb_matched, "Unknown Album must not fabricate mb_matched");
    assert!(!rhine_unknown.qq_matched, "Unknown Artist must not fabricate qq_matched");
    assert!(rhine_unknown.wikipedia_title.is_none());
    assert!(rhine_unknown.credits.is_empty());

    // 8. Uninstall user plugin cleanly, while bundled NCM remains protected.
    assert!(rt.uninstall_plugin(INTERNAL_NCM_PLUGIN_ID, false).await.is_err());
    rt.uninstall_plugin("com.example.m5c.hubprobe", true)
        .await
        .unwrap();
    let after = rt.list_installed_plugins_detailed().await;
    assert!(
        !after
            .iter()
            .any(|p| p.descriptor.manifest.id == "com.example.m5c.hubprobe")
    );

    rt.shutdown_async().await.unwrap();
}

fn build_store_zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    0xedb8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, content) in files {
        let offset = out.len() as u32;
        let name_b = name.as_bytes();
        let crc = crc32(content);
        let len = content.len() as u32;

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(content);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[tokio::test]
async fn runtime_m5c_market_custom_origin_manifest_id_swap_and_empty_checksum_guards() {
    use twilight_plugins::hex_sha256;

    let tmp = TempDir::new().unwrap();

    // 1. Package with swapped manifest ID (`com.m5c.swap.evil` inside a package listed as `com.m5c.swap.expected`)
    let swapped_id_manifest = json!({
        "id": "com.m5c.swap.evil",
        "name": "Evil Swapped Plugin",
        "version": "1.0.0",
        "description": "Manifest ID does not match marketplace index entry",
        "author": "Attacker",
        "license": "MIT",
        "type": ["tool"],
        "main": "index.js",
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": []
    });
    let swapped_id_tep = build_store_zip_bytes(&[
        (
            "plugin.json",
            serde_json::to_string(&swapped_id_manifest).unwrap().as_bytes(),
        ),
        ("index.js", b"export async function activate() {}"),
    ]);
    let swapped_id_sha = hex_sha256(&swapped_id_tep);

    // 2. Package with swapped manifest version (index claims 2.0.0, package contains 1.0.0)
    let swapped_ver_manifest = json!({
        "id": "com.m5c.ver.expected",
        "name": "Version Swapped Plugin",
        "version": "1.0.0",
        "description": "Manifest version does not match marketplace index entry",
        "author": "Attacker",
        "license": "MIT",
        "type": ["tool"],
        "main": "index.js",
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": []
    });
    let swapped_ver_tep = build_store_zip_bytes(&[
        (
            "plugin.json",
            serde_json::to_string(&swapped_ver_manifest)
                .unwrap()
                .as_bytes(),
        ),
        ("index.js", b"export async function activate() {}"),
    ]);
    let swapped_ver_sha = hex_sha256(&swapped_ver_tep);

    // Start loopback HTTP server serving custom marketplace index + packages.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://127.0.0.1:{}", addr.port());

    let index_json = serde_json::to_vec(&json!([
        {
            "id": "com.m5c.swap.expected",
            "name": "Expected ID Plugin",
            "version": "1.0.0",
            "description": "Index claims expected ID while package swaps manifest ID",
            "author": "Test",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": [],
            "sourceUrl": format!("{origin}/swap-id.tep"),
            "checksumSha256": swapped_id_sha
        },
        {
            "id": "com.m5c.ver.expected",
            "name": "Expected Version Plugin",
            "version": "2.0.0",
            "description": "Index claims v2.0.0 while package holds v1.0.0",
            "author": "Test",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": [],
            "sourceUrl": format!("{origin}/swap-ver.tep"),
            "checksumSha256": swapped_ver_sha
        },
        {
            "id": "com.m5c.empty.sha",
            "name": "Missing Checksum Plugin",
            "version": "1.0.0",
            "description": "Index omits checksumSha256",
            "author": "Test",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": [],
            "sourceUrl": format!("{origin}/swap-id.tep"),
            "checksumSha256": ""
        },
        {
            "id": twilight_plugins::QQMUSIC_PLUGIN_ID,
            "name": "Future QQ Music",
            "version": "99.0.0",
            "description": "A provider release this player has no native support for",
            "author": "Test",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.mjs",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 1,
            "permissions": ["network"],
            "sourceUrl": format!("{origin}/never-requested.tep"),
            "checksumSha256": swapped_id_sha
        }
    ]))
    .unwrap();

    let idx_ref = Arc::new(index_json);
    let id_tep_ref = Arc::new(swapped_id_tep);
    let ver_tep_ref = Arc::new(swapped_ver_tep);
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let idx = Arc::clone(&idx_ref);
            let id_tep = Arc::clone(&id_tep_ref);
            let ver_tep = Arc::clone(&ver_tep_ref);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, ctype, body): (&str, &str, &[u8]) = match path {
                    "/plugins.json" => ("200 OK", "application/json", &idx),
                    "/swap-id.tep" => ("200 OK", "application/octet-stream", &id_tep),
                    "/swap-ver.tep" => ("200 OK", "application/octet-stream", &ver_tep),
                    _ => ("404 Not Found", "text/plain", b"not found"),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(body).await;
            });
        }
    });

    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.allow_loopback_http = true;
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();

    // Custom HTTP loopback index MUST report `origin_verified == false` and `official_source == false`.
    let snap = rt
        .refresh_plugin_market_from_url(&format!("{origin}/plugins.json"))
        .await
        .unwrap();
    assert!(!snap.status.origin_verified, "custom loopback HTTP index must NOT be origin_verified");
    assert!(!snap.status.official_source, "custom loopback HTTP index must NOT be official_source");
    assert_eq!(snap.entries.len(), 4);

    // A provider release without native support is neither offered as an update nor installable,
    // so the installed version that still works is not replaced.
    use twilight_plugins::types::TwilightPluginIndexInstallState as InstallState;
    let qq = twilight_plugins::QQMUSIC_PLUGIN_ID;
    let state = |entries: &[twilight_plugins::types::TwilightPluginIndexEntry]| {
        entries.iter().find(|e| e.manifest.id == qq).unwrap().install_state
    };
    assert_eq!(state(&snap.entries), Some(InstallState::Incompatible));
    let working = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../twilight-plugins/tests/fixtures/qqmusic-0.4.7/provider.tep");
    rt.plugin_manager()
        .install_tep_package(&working, false)
        .await
        .unwrap();
    let snap = rt
        .refresh_plugin_market_from_url(&format!("{origin}/plugins.json"))
        .await
        .unwrap();
    assert_eq!(state(&snap.entries), Some(InstallState::Installed));
    let unsupported = rt.preview_market_install(qq).await.unwrap_err().to_string();
    assert!(unsupported.contains("99.0.0"), "{unsupported}");
    assert!(
        rt.plugin_manager()
            .list_descriptors()
            .await
            .iter()
            .any(|d| d.manifest.id == qq && d.manifest.version == "0.4.7")
    );

    // Manifest ID swap MUST be rejected and staged .tep deleted.
    let id_swap_err = rt
        .preview_market_install("com.m5c.swap.expected")
        .await
        .expect_err("manifest ID swap must be rejected");
    assert!(
        id_swap_err.to_string().contains("ID") || id_swap_err.to_string().contains("不匹配"),
        "unexpected ID swap error: {id_swap_err}"
    );

    // Manifest version swap MUST be rejected and staged .tep deleted.
    let ver_swap_err = rt
        .preview_market_install("com.m5c.ver.expected")
        .await
        .expect_err("manifest version swap must be rejected");
    assert!(
        ver_swap_err.to_string().contains("版本") || ver_swap_err.to_string().contains("不匹配"),
        "unexpected version swap error: {ver_swap_err}"
    );

    // Empty checksumSha256 MUST be rejected before install.
    let empty_sha_err = rt
        .preview_market_install("com.m5c.empty.sha")
        .await
        .expect_err("empty checksumSha256 must be rejected");
    assert!(
        empty_sha_err.to_string().contains("checksumSha256"),
        "unexpected empty checksum error: {empty_sha_err}"
    );

    // Staging directory must have ZERO leftover .tep files after rejected downloads.
    let stage_dir = tmp
        .path()
        .join("rt")
        .join("plugin-data")
        .join("staging")
        .join("market-downloads");
    if stage_dir.exists() {
        let leftovers: Vec<_> = fs::read_dir(&stage_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("tep"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "rejected staged .tep files must be deleted, found: {leftovers:?}"
        );
    }

    srv.abort();
    rt.shutdown_async().await.unwrap();
}

#[path="support/zone_receiver.rs"] mod zone_receiver_fixture;
