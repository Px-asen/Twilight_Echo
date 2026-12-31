use aes::Aes128;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockEncrypt, KeyInit};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use flate2::Compression;
use flate2::write::GzEncoder;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use twilight_plugins::ncm::cache::{NcmSongCache, canonicalize_cdn_asset_key};
use twilight_plugins::ncm::cloud::{CoreNcmCloudTransferService, parse_cloud_filename};
use twilight_plugins::ncm::crypto::{
    cloudmusic_dll_encode_id, eapi, eapi_res_decrypt, generate_device_id, linuxapi,
    render_qr_png_data_uri, weapi, xeapi_decrypt_response, xeapi_encrypt_with_server_key,
    xeapi_sign,
};
use twilight_plugins::ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway};
use twilight_plugins::ncm::listening::{
    CoreNcmListeningSync, NcmListeningReportInput, ReportListeningFn,
};
use twilight_plugins::ncm::ncbl::{
    NCBL_HEADER_LEN, NCBL_MAGIC, decode_ncbl_v3_with_key_a, encode_ncbl_v3,
};
use twilight_plugins::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};

const EAPI_KEY: &[u8; 16] = b"e82ckenh8dichen8";

fn eapi_encrypt_raw(plaintext: &[u8]) -> Vec<u8> {
    let cipher = Aes128::new_from_slice(EAPI_KEY).unwrap();
    let pad = 16 - (plaintext.len() % 16);
    let mut buf = Vec::with_capacity(plaintext.len() + pad);
    buf.extend_from_slice(plaintext);
    buf.resize(plaintext.len() + pad, pad as u8);
    for chunk in buf.chunks_exact_mut(16) {
        cipher.encrypt_block(chunk.into());
    }
    buf
}

#[test]
fn weapi_eapi_linuxapi_xeapi_and_qr_png_match_protocol_vectors() {
    // 1. WEAPI
    let w = weapi(r#"{"id":"123"}"#).unwrap();
    assert!(!w.params.is_empty());
    assert_eq!(w.enc_sec_key.len(), 256);
    assert!(
        w.enc_sec_key
            .chars()
            .all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    );

    // 2. EAPI request + gunzip response decrypt
    let e = eapi("/api/song/enhance/player/url/v1", r#"{"ids":"[123]"}"#).unwrap();
    assert!(!e.params.is_empty());
    assert!(e.params.chars().all(|c| matches!(c, '0'..='9' | 'A'..='F')));

    let expected_json = br#"{"code":200,"data":[{"id":123,"url":"https://cdn/1.flac"}]}"#;
    let encrypted_plain = eapi_encrypt_raw(expected_json);
    assert_eq!(eapi_res_decrypt(&encrypted_plain).unwrap(), expected_json);

    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(expected_json).unwrap();
    let gz_bytes = gz.finish().unwrap();
    let encrypted_gz = eapi_encrypt_raw(&gz_bytes);
    assert_eq!(eapi_res_decrypt(&encrypted_gz).unwrap(), expected_json);

    // 3. LINUXAPI
    let l =
        linuxapi(r#"{"method":"POST","url":"https://music.163.com/api/v1","params":{}}"#).unwrap();
    assert!(!l.eparams.is_empty());

    // 4. XEAPI X25519 ECDH + HKDF double HMAC-SHA256 + AES-128-GCM + AES-128-ECB full server roundtrip
    let server_secret = x25519_dalek::StaticSecret::from([42u8; 32]);
    let server_pub = x25519_dalek::PublicKey::from(&server_secret);
    let dyn_key: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let payload_text = r#"{"trackId":"9876"}"#;

    let sealed = xeapi_encrypt_with_server_key(
        server_pub.as_bytes(),
        &dyn_key,
        "pc",
        "server-sk",
        "3.1.3",
        "sess-1",
        payload_text,
    )
    .unwrap();
    assert!(!sealed.b_header.is_empty());
    assert!(!sealed.r_header.is_empty());
    assert!(!xeapi_sign("1700000000000", "nonce1").unwrap().is_empty());

    // Server side decrypts `S` header using server_secret & client ephem_pub
    let s_blob = B64.decode(&sealed.s_header).unwrap();
    let ephem_pub_bytes: [u8; 32] = s_blob[..32].try_into().unwrap();
    let iv: [u8; 12] = s_blob[32..44].try_into().unwrap();
    let ct_tag = &s_blob[44..];
    let shared = server_secret.diffie_hellman(&x25519_dalek::PublicKey::from(ephem_pub_bytes));
    let mut prk_m = <Hmac<Sha256> as Mac>::new_from_slice(&[0u8; 32]).unwrap();
    prk_m.update(shared.as_bytes());
    let prk = prk_m.finalize().into_bytes();
    let mut okm_m = <Hmac<Sha256> as Mac>::new_from_slice(&prk).unwrap();
    okm_m.update(&ephem_pub_bytes);
    okm_m.update(&[1u8]);
    let aes_key = &okm_m.finalize().into_bytes()[..16];
    let gcm = Aes128Gcm::new_from_slice(aes_key).unwrap();
    let opened = gcm
        .decrypt(Nonce::from_slice(&iv), Payload::from(ct_tag))
        .unwrap();
    let opened_str = String::from_utf8(opened).unwrap();
    let parts: Vec<&str> = opened_str.split('|').collect();
    assert_eq!(B64.decode(parts[0]).unwrap(), dyn_key);
    assert_eq!(parts[1], "pc");
    assert_eq!(parts[2], "server-sk");

    // Decrypt params using recovered dyn_key
    let decrypted_params = xeapi_decrypt_response(sealed.params.as_bytes(), &dyn_key).unwrap();
    assert_eq!(String::from_utf8(decrypted_params).unwrap(), payload_text);

    // 5. QR PNG data URI + anonymous ID helpers
    let qr_uri = render_qr_png_data_uri("https://music.163.com/login?codekey=demo123", 4).unwrap();
    assert!(qr_uri.starts_with("data:image/png;base64,"));
    let png_bytes = B64
        .decode(qr_uri.trim_start_matches("data:image/png;base64,"))
        .unwrap();
    assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

    let dev = generate_device_id();
    assert_eq!(dev.len(), 52);
    assert!(!cloudmusic_dll_encode_id(&dev).is_empty());

    let _ = std::marker::PhantomData::<Pkcs7>;
    let _ = Aes128::new_from_slice(EAPI_KEY).unwrap();
}

#[test]
fn ncbl_v3_roundtrip_verifies_header_rsa_chacha20_and_zstd() {
    let key_a = [0x91u8; 32];
    let meta = r#"{"os":"pc","uid":"1001"}"#;
    let ndjson = concat!(
        r#"{"action":"play","json":{"id":"555","time":120}}"#,
        "\n",
        r#"{"action":"playduration","json":{"id":"555","duration":120}}"#,
        "\n"
    );
    let built = encode_ncbl_v3("ncmlog_test_plv.ncbl", meta, ndjson, 7, &[], Some(key_a)).unwrap();
    assert!(built.bytes.len() > NCBL_HEADER_LEN);
    assert_eq!(&built.bytes[..4], NCBL_MAGIC);

    let decoded = decode_ncbl_v3_with_key_a(&built.bytes, &built.key_a).unwrap();
    assert_eq!(decoded.version, 3);
    assert_eq!(decoded.base_seq, 7);
    assert_eq!(decoded.meta_json, meta);
    assert_eq!(decoded.records_ndjson, ndjson);
}

#[test]
fn cookie_parser_preserves_plus_without_url_decoding() {
    let raw = "MUSIC_U=abc+def/ghi==; __csrf=xyz+123";
    let parsed = PureRustNcmGateway::parse_raw_cookie_map(raw);
    assert_eq!(
        parsed.get("MUSIC_U").map(String::as_str),
        Some("abc+def/ghi==")
    );
    assert_eq!(parsed.get("__csrf").map(String::as_str), Some("xyz+123"));
}

#[tokio::test]
async fn gateway_cloud_cache_and_listening_sync_end_to_end_over_loopback() {
    let uploaded_log_files: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let nos_uploads: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let observed_no_cookie_hdrs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let log_files_srv = uploaded_log_files.clone();
    let nos_srv = nos_uploads.clone();
    let no_cookie_srv = observed_no_cookie_hdrs.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let log_files = log_files_srv.clone();
            let nos = nos_srv.clone();
            let no_cookie_hdrs = no_cookie_srv.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                let mut expected_len = None;
                let mut header_end = None;
                loop {
                    let n = sock.read(&mut tmp_b).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr_s = String::from_utf8_lossy(&buf[..pos + 4]);
                        for line in hdr_s.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                expected_len = v.trim().parse::<usize>().ok();
                            }
                        }
                    }
                    if let (Some(he), Some(cl)) = (header_end, expected_len) {
                        if buf.len() >= he + cl {
                            break;
                        }
                    } else if header_end.is_some() && expected_len.is_none() {
                        break;
                    }
                }
                let he = header_end.unwrap_or(buf.len());
                let hdr_text = String::from_utf8_lossy(&buf[..he]);
                let first_line = hdr_text.lines().next().unwrap_or("");
                let body_slice = &buf[he..];

                let (status_hdr, resp_body): (&str, Vec<u8>) =
                    if first_line.contains("/login/qrcode/unikey") {
                        (
                            "200 OK",
                            json!({ "code": 200, "unikey": "qr-key-99" })
                                .to_string()
                                .into_bytes(),
                        )
                    } else if first_line.contains("/eapi/login/qrcode/client/login") {
                        no_cookie_hdrs.lock().await.push(hdr_text.to_string());
                        (
                            "200 OK",
                            json!({ "code": 801, "message": "waiting" })
                                .to_string()
                                .into_bytes(),
                        )
                    } else if first_line.contains("/weapi/nos/token/alloc") {
                        (
                            "200 OK",
                            json!({
                                "code": 200,
                                "result": {
                                    "objectKey": "obj/track.flac",
                                    "token": "nos-tok-1",
                                    "resourceId": "777",
                                    "bucket": "testbucket"
                                }
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else if first_line.contains("/testbucket/") {
                        nos.lock().await.push(first_line.to_string());
                        (
                            "200 OK",
                            json!({ "requestId": "nos-1" }).to_string().into_bytes(),
                        )
                    } else if first_line.contains("/weapi/upload/cloud/info/v2") {
                        (
                            "200 OK",
                            json!({ "code": 200, "songId": "cloud-777" })
                                .to_string()
                                .into_bytes(),
                        )
                    } else if first_line.contains("/weapi/cloud/pub/v2") {
                        ("200 OK", json!({ "code": 200 }).to_string().into_bytes())
                    } else if first_line.contains("/api/clientlog/encrypt/upload") {
                        let body_s = String::from_utf8_lossy(body_slice);
                        let fname = body_s.split_once("filename=\"").unwrap().1
                            .split('"').next().unwrap();
                        let mut files = log_files.lock().await;
                        files.push(fname.to_string());
                        assert!(body_slice.windows(4).any(|w| w == b"NCBL"));
                        let status = if files.len() == 3 { "503 Service Unavailable" } else { "200 OK" };
                        let receipt = json!({ "code": 200, "data":{"successfiles":[fname]} });
                        (status, receipt.to_string().into_bytes())
                    } else if first_line.contains("/cdn/slow.flac") {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        ("200 OK", b"SLOW-AUDIO-DATA".to_vec())
                    } else if first_line.contains("/cdn/song.flac") {
                        ("200 OK", b"fLaC-MOCK-AUDIO-STREAM".to_vec())
                    } else {
                        ("200 OK", json!({ "code": 200 }).to_string().into_bytes())
                    };

                let resp = format!(
                    "HTTP/1.1 {status_hdr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(&resp_body).await;
            });
        }
    });

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(
        http.clone(),
        NcmGatewayConfig {
            domain: base.clone(),
            api_domain: base.clone(),
            xeapi_domain: base.clone(),
            clientlog_domain: base.clone(),
            nos_upload_domain: base.clone(),
            allow_loopback_http: true,
            ..Default::default()
        },
    );

    // QR Key + QR Create PNG
    let qr_key = gw.invoke("/login/qr/key", &json!({})).await.unwrap();
    assert_eq!(qr_key.body["unikey"], "qr-key-99");
    let qr_create = gw
        .invoke(
            "/login/qr/create",
            &json!({ "key": "qr-key-99", "qrimg": true }),
        )
        .await
        .unwrap();
    assert!(
        qr_create.body["data"]["qrimg"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );

    // Scrobble v1 sequential NCBL _plv -> _pld
    let scrobble = gw
        .invoke(
            "/scrobble/v1",
            &json!({
                "id": "12345",
                "sourceid": "pl-1",
                "source": "playlist",
                "time": 95,
                "cookie": "MUSIC_U=tok+1=="
            }),
        )
        .await
        .unwrap();
    assert_eq!(scrobble.body["code"], 200);
    let uploads = uploaded_log_files.lock().await.clone();
    assert_eq!(uploads.len(), 2);
    assert!(uploads.iter().all(|name| name.starts_with("op_")));
    assert_ne!(uploads[0], uploads[1]);
    let unavailable = gw.invoke(
        "/scrobble/v1",
        &json!({"id": "12345", "time": 53, "cookie": "MUSIC_U=fixture"}),
    ).await.unwrap_err();
    assert!(unavailable.to_string().contains("HTTP 503"));
    assert_eq!(uploaded_log_files.lock().await.len(), 3, "do not send PLD after a failed PLV");

    // Cloud Drive Upload end-to-end
    let tmp = TempDir::new().unwrap();
    let parsed_meta = parse_cloud_filename(&tmp.path().join("Kenshi Yonezu - Lemon.flac"));
    assert_eq!(parsed_meta.artist, "Kenshi Yonezu");
    assert_eq!(parsed_meta.title, "Lemon");

    let local_audio = tmp.path().join("Kenshi Yonezu - Lemon.flac");
    fs::write(&local_audio, b"fLaC-DUMMY-DATA").unwrap();
    let cloud = CoreNcmCloudTransferService::new(gw.clone());
    let up_res = cloud
        .upload_file(
            &local_audio,
            "MUSIC_U=tok+1==",
            None,
            None,
            Some("STRAY SHEEP"),
        )
        .await
        .unwrap();
    assert_eq!(up_res.song_id, "cloud-777");
    assert!(up_res.private_cloud_published);
    assert_eq!(nos_uploads.lock().await.len(), 1);

    // CoreNcmListeningSync deduplication + 10s rule
    let sync = CoreNcmListeningSync::new();
    let call_cnt = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_cnt2 = call_cnt.clone();
    let dispatcher: ReportListeningFn = Arc::new(move |_in| {
        let c = call_cnt2.clone();
        Box::pin(async move {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({ "code": 200 }))
        })
    });
    let short_out = sync
        .submit_if_eligible(
            NcmListeningReportInput {
                session_key: "s1".into(),
                track_id: "10".into(),
                source_id: "p1".into(),
                source_type: "playlist".into(),
                played_seconds: 5,
                duration_seconds: 180,
                end_action: None,
                bitrate: None,
            },
            &dispatcher,
        )
        .await
        .unwrap();
    assert!(!short_out.accepted);

    let ok_out = sync
        .submit_if_eligible(
            NcmListeningReportInput {
                session_key: "s1".into(),
                track_id: "10".into(),
                source_id: "p1".into(),
                source_type: "playlist".into(),
                played_seconds: 45,
                duration_seconds: 180,
                end_action: None,
                bitrate: None,
            },
            &dispatcher,
        )
        .await
        .unwrap();
    assert!(ok_out.accepted);
    let dup_out = sync
        .submit_if_eligible(
            NcmListeningReportInput {
                session_key: "s1".into(),
                track_id: "10".into(),
                source_id: "p1".into(),
                source_type: "playlist".into(),
                played_seconds: 45,
                duration_seconds: 180,
                end_action: None,
                bitrate: None,
            },
            &dispatcher,
        )
        .await
        .unwrap();
    assert!(!dup_out.accepted);
    assert_eq!(call_cnt.load(std::sync::atomic::Ordering::SeqCst), 1);

    // NcmSongCache: CDN key strips volatile token/host, delayed cache timer, AutoMix deadline
    let k1 = canonicalize_cdn_asset_key(
        "999",
        "lossless",
        "https://m7.music.126.net/a1/song.flac?authSecret=xyz",
    );
    let k2 = canonicalize_cdn_asset_key(
        "999",
        "lossless",
        "https://m8.music.126.net/b2/song.flac?authSecret=123",
    );
    assert_eq!(k1, k2);

    let cache = NcmSongCache::new(tmp.path().join("song-cache"))
        .with_timings(Duration::from_millis(60), Duration::from_millis(120))
        .with_allow_loopback_http(true);
    let song_url = format!("{base}/cdn/song.flac?sig=1");
    cache
        .schedule_delayed_cache(
            http.clone(),
            "999".into(),
            "lossless".into(),
            song_url.clone(),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let cached: Value = cache
        .get_cached("999", "lossless", &song_url)
        .await
        .map(|c| json!({ "bytes": c.size_bytes }))
        .unwrap_or(Value::Null);
    assert_eq!(cached["bytes"], 22);

    // Slow AutoMix times out deterministically
    let slow_res = cache
        .prepare_auto_mix_song(&http, "888", "lossless", &format!("{base}/cdn/slow.flac"))
        .await;
    assert!(slow_res.is_err());

    // noCookie=true suppresses anonymous cookies & ua forwards literally
    gw.set_anonymous_cookie("MUSIC_A=anon-secret; __csrf=anoncsrf".into())
        .await;
    let qr_check = gw
        .invoke(
            "/login/qr/check",
            &json!({
                "key": "qr-key-99",
                "noCookie": true,
                "ua": "TwilightTestAgent/9.9",
                "crypto": "eapi"
            }),
        )
        .await
        .unwrap();
    assert_eq!(qr_check.body["code"], 801);
    let captured_hdr = observed_no_cookie_hdrs.lock().await;
    let last_hdr = captured_hdr.last().unwrap().to_ascii_lowercase();
    assert!(last_hdr.contains("user-agent: twilighttestagent/9.9"));
    assert!(!last_hdr.contains("cookie:"));

    server.abort();
}
