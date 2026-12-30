//! The pinned `com.twilightecho.provider.kugou` releases in [`PINS`] keep its account, catalog
//! and playback logic; its KuGouMusicApi recipes run in the confined JS runtime instead of
//! starting a Node loopback server (with optional loopback `externalBaseUrl` forwarding).
//!
//! ## Capability & Credential Boundaries
//!
//! All provider routes (except `checkLogin` and `logout`) require user disclaimer consent
//! (`disclaimer === "kugoumusic-v1"`).
//!
//! - **Unauthenticated / Public / Device-Scoped / QR-Initiation** (no user `token` + `userid`):
//!   - `searchSongs` (`songsearch.kugou.com/song_search_v2`)
//!   - `searchPlaylists` (`msearchcdn.kugou.com/api/v3/search/special`)
//!   - `searchArtists` (`msearchcdn.kugou.com/api/v3/search/singer`)
//!   - `ensureDevice` (`userservice.kugou.com/risk/v2/r_register_dev`, RSA + AES-128-CBC)
//!   - `getQrLogin` / `checkQrLogin` (`login-user.kugou.com/v2/qrcode`, `/v2/get_userinfo_qrcode`)
//!   - `fetchPlaylistTracks` (`gateway.kugou.com/pubsongs/v2/get_other_list_file_nofilt`)
//!   - `fetchRecommendPlaylists` / `fetchDiscoveryPlaylists` (`gateway.kugou.com/v2/special_recommend`)
//!   - `fetchRecommendSongs` (`daily`: `/everyday_song_recommend`; `rising`: `/openapi/kmr/v2/rank/audio`)
//!   - `fetchPersonalFm` (`gateway.kugou.com/v2/personal_recommend`)
//!   - `fetchArtistTopSongs` / `fetchArtistAlbums` / `fetchArtistIntro` / `fetchAlbumTracks`
//!     (0.4.2; `gateway.kugou.com`, see [`Provider::api`])
//!   - `getLyrics` (`lyrics.kugou.com/v1/search` + `/download`, KRC XOR + zlib decode)
//! - **Strictly Authenticated** (require live user `token` + non-zero `userid`):
//!   - `getPlaybackUrl` (`gateway.kugou.com/v5/url` + quality ladder -> `GrantedMedia`)
//!   - `fetchUserLibrary` (`gateway.kugou.com/v7/get_all_list`)
//!   - `getProfile` / `checkLogin` / post-QR session check (`gateway.kugou.com/v3/get_my_info`)
use super::{
    official_bili::{Entry, between},
    official_transport::Provider,
};
use crate::{PluginError, Result, TwilightPluginManifest};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rquickjs::{Ctx, Function};
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
use std::{io::Read, path::Path};
const PUBLIC_KEY: &str = include_str!("kugou_device_public.pem");
#[path = "kugou_external.rs"]
pub(super) mod external;
#[cfg(any(test, feature = "provider-fixtures"))]
#[path = "official_kugou_fixture.rs"]
pub(super) mod fixture;
pub(crate) const ID: &str = "com.twilightecho.provider.kugou";
pub(crate) const PINS: &[(&str, &str)] = &[
    ("0.3.0", "eba0429af28bd7974b474e97a9ebb65eab22fca6b5bbd576daaac8bfe8016203"),
    ("0.4.2", "76adac7c61b9ecb4f5550b9738af3de1abe29ef1ba7c8f03015683691d97928f"),
    ("0.4.3", "861f63274f6ecf0744a50e423ff84ca3a8ffbc5d7be32787ab47ad412f011ac0"),
];
pub(super) fn entry(m: &TwilightPluginManifest, root: &Path) -> Result<Option<Entry>> {
    let Some(&(version, digest)) = PINS.iter().find(|(v, _)| *v == m.version) else {
        return Ok(None);
    };
    let Some((path, mut s)) =
        super::official_transport::pinned_entry(m, root, ID, version, digest)?
    else {
        return Ok(None);
    };
    between(
        &mut s,
        "import { randomBytes",
        "const PROVIDER_ID",
        "import {createHash,createCipheriv,createDecipheriv,randomBytes,randomUUID} from 'node:crypto';\n",
    )?;
    between(
        &mut s,
        "let embeddedServiceStart",
        "const qrSessions",
        "async function stopEmbeddedService() {}\n",
    )?;
    between(
        &mut s,
        "async function resolveAdapterBaseUrl()",
        "async function readDevice()",
        "",
    )?;
    let start = s
        .find("async function adapterRequest(")
        .ok_or_else(|| PluginError::InvalidInput("missing fixed KuGou request adapter".into()))?;
    let end = s
        .find("async function adapterCredentials()")
        .ok_or_else(|| {
            PluginError::InvalidInput("missing fixed KuGou credentials boundary".into())
        })?;
    let external = s[start..end]
        .replace(
            "async function adapterRequest(pathname, params, options = {})",
            "async function kugouExternalRequest(pathname, params, options = {}, externalBaseUrl)",
        )
        .replace("await resolveAdapterBaseUrl()", "externalBaseUrl")
        .replace("fetchJsonWithTimeout(", "kugouExternalFetch(");
    between(
        &mut s,
        "async function adapterRequest(",
        "async function adapterCredentials()",
        &format!(
            "{}\n{}\n{}\nconst {{adapterRequest,kugouExternalFetch}}=createNativeKugouAdapter({{createHash, createCipheriv, createDecipheriv, randomBytes, randomUUID, createKugouRoutes, readDevice, readAuth, readConfig, requireContext, DEVICE_KEY, REQUEST_TIMEOUT_MS, fetchJsonWithTimeout, parseSetCookieHeader, persistAdapterCookies, assertAdapterSuccess, abortError, kugouExternalRequest}});\n",
            include_str!("kugou_api.mjs"),
            include_str!("kugou_native_adapter.mjs"),
            external
        ),
    )?;
    between(
        &mut s,
        "async function createStreamToken(",
        "async function fetchJsonWithTimeout(",
        "async function createStreamToken(entry){return globalThis.__twilight_issue_provider_audio(JSON.stringify([entry.directUrl]),'', 'Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi');}\n\n",
    )?;
    s = s.replace(
        "http://msearchcdn.kugou.com/",
        "https://msearchcdn.kugou.com/",
    );
    s=s.replace("服务已内置于插件（仅监听本机回环地址，随应用启动/退出）；高级用户可改为连接本机已部署的 KuGouMusicApi 地址，禁止配置公共 API 或第三方代理。","公开搜索无需登录。播放和访问个人歌单前请扫码登录酷狗音乐账号。");
    s = s.replace(
        "设置已保存：使用插件内置服务，随应用自动启动。",
        "设置已保存：使用原生酷狗音乐服务。",
    );
    s = s.replace(
        "确认免责声明并配置本机 KuGouMusicApi 服务",
        "确认使用须知并启用酷狗音乐",
    );
    // These are recoverable account/configuration states, not runtime failures.
    for error in ["CONSENT_ERROR", "'酷狗音乐需要先扫码登录'", "'请先选择“我已阅读并同意免责声明”'"] {
        s = s.replace(
            &format!("throw new Error({error})"),
            &format!("throw Object.assign(new Error({error}),{{name:'UserActionRequired'}})"),
        );
    }
    Ok(Some(Entry {
        path,
        source: s,
        provider: Provider::Kugou,
    }))
}

pub(super) fn install(c: &Ctx<'_>) -> Result<()> {
    let public = RsaPublicKey::from_public_key_pem(PUBLIC_KEY)
        .map_err(|e| PluginError::Runtime(format!("invalid fixed KuGou public key: {e}")))?;
    let error = |message: &str| rquickjs::Error::new_from_js_message("JS", "KuGou Music", message);
    c.globals()
        .set(
            "__twilight_kugou_rsa",
            Function::new(
                c.clone(),
                move |text: String, raw: bool| -> rquickjs::Result<String> {
                    let bytes = text.as_bytes();
                    let encrypted = if raw {
                        if bytes.len() > public.size() {
                            return Err(error("KuGou account payload exceeds RSA block"));
                        }
                        let mut block = vec![0; public.size()];
                        block[..bytes.len()].copy_from_slice(bytes);
                        let value = rsa::BigUint::from_bytes_be(&block);
                        if &value >= public.n() {
                            return Err(error("invalid KuGou RSA block"));
                        }
                        let value = value.modpow(public.e(), public.n()).to_bytes_be();
                        let mut padded = vec![0; public.size()];
                        let start = padded.len() - value.len();
                        padded[start..].copy_from_slice(&value);
                        padded
                    } else {
                        public
                            .encrypt(&mut rand::rngs::OsRng, Pkcs1v15Encrypt, bytes)
                            .map_err(|_| error("KuGou device encryption failed"))?
                    };
                    Ok(encrypted.iter().map(|b| format!("{b:02x}")).collect())
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    c.globals()
        .set(
            "__twilight_kugou_qr",
            Function::new(c.clone(), move |url: String| -> rquickjs::Result<String> {
                crate::ncm::crypto::render_qr_png_data_uri(&url, 6)
                    .map_err(|_| error("KuGou QR encoding failed"))
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    c.globals()
        .set(
            "__twilight_kugou_krc",
            Function::new(
                c.clone(),
                move |encoded: String| -> rquickjs::Result<String> {
                    decode_krc(&encoded).map_err(|_| error("invalid KuGou lyrics"))
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))
}
fn decode_krc(encoded: &str) -> Result<String> {
    if encoded.len() > 8 * 1024 * 1024 {
        return Err(PluginError::InvalidInput("KRC too large".into()));
    }
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| PluginError::InvalidInput("invalid KRC base64".into()))?;
    if !bytes.starts_with(b"krc1") {
        return Err(PluginError::InvalidInput("invalid KRC header".into()));
    }
    const KEY: [u8; 16] = [
        64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
    ];
    let packed = bytes[4..]
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect::<Vec<_>>();
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(packed.as_slice())
        .take(8 * 1024 * 1024 + 1)
        .read_to_string(&mut text)?;
    if text.len() > 8 * 1024 * 1024 {
        return Err(PluginError::InvalidInput("KRC text too large".into()));
    }
    Ok(text)
}
#[cfg(test)]
mod tests {
    use crate::{
        ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
        proxy::ProxyAwareHttpClient,
        runtime::manager::{PluginManager, PluginManagerConfig},
    };
    use serde_json::json;
    #[tokio::test]
    async fn original_consent_search_qr_library_playback_lyrics_and_logout() {
        for (version, _) in super::PINS {
            check_release(version).await;
        }
    }
    async fn check_release(version: &str) {
        let t = tempfile::tempdir().unwrap();
        super::super::official_bili_fixture::install_pinned(
            &format!("kugou-{version}"),
            &t.path().join("bundled/kugou"),
        )
        .unwrap();
        let h = ProxyAwareHttpClient::new(Default::default())
            .unwrap()
            .with_offline_bili();
        let p = PluginManager::new(
            PluginManagerConfig {
                plugins_dir: t.path().join("plugins"),
                bundled_plugins_dir: Some(t.path().join("bundled")),
                data_root: t.path().join("data"),
                state_file: t.path().join("states.json"),
                host_version: "2.0.3".into(),
                allow_loopback_http: false,
                idle_hibernate_ms: 300000,
                official_ncm_login_available: false,
            },
            h.clone(),
            PureRustNcmGateway::new(h, NcmGatewayConfig::default()),
            None,
        );
        let id = "com.twilightecho.provider.kugou";
        p.discover_plugins().await.unwrap();
        p.ensure_plugin_active(id).await.unwrap();
        let src = "kugou";
        // The search page fans out to all three methods before the user opens settings.
        for method in ["searchSongs", "searchPlaylists", "searchArtists"] {
            let error = p.invoke_provider(id, src, method, &[json!("月光")], None).await.unwrap_err();
            assert!(matches!(error, crate::PluginError::InvalidInput(_)), "{error}");
            assert!(error.to_string().contains("确认"), "{error}");
        }
        let old = "http://127.0.0.1:34251";
        p.settings_repository()
            .set(
                id,
                "apiConfig",
                json!({"schemaVersion":2,"externalBaseUrl":old}),
                false,
            )
            .unwrap();
        let form = p
            .invoke_command(id, "kugou.settings", &[json!({"source":"settingsPanel"})])
            .await
            .unwrap();
        assert_eq!(form["fields"].as_array().unwrap().len(), 2);
        assert_eq!(
            p.settings_repository()
                .get(id, "apiConfig")
                .unwrap()
                .unwrap()["externalBaseUrl"],
            old
        );
        p.invoke_command(
            id,
            "kugou.settings",
            &[json!({"disclaimer":"kugoumusic-v1","apiBaseUrl":""})],
        )
        .await
        .unwrap();
        assert_eq!(
            p.settings_repository()
                .get(id, "apiConfig")
                .unwrap()
                .unwrap()["externalBaseUrl"],
            ""
        );
        for (method, field, value) in [
            ("searchSongs", "title", "月光练习曲"),
            ("searchPlaylists", "name", "原生测试集"),
            ("searchArtists", "name", "回声实验室"),
        ] {
            let result = p
                .invoke_provider(id, src, method, &[json!("月光")], None)
                .await
                .unwrap();
            assert_eq!(result["items"][0][field], value, "{result}");
        }
        if version != "0.3.0" {
            let call = |method, id_value| {
                let p = &p;
                async move { p.invoke_provider(id, src, method, &[json!(id_value)], None).await }
            };
            let songs = call("fetchArtistTopSongs", "41").await.unwrap();
            assert_eq!(songs[0]["title"], "月光练习曲", "{songs}");
            assert_eq!(songs[0]["artists"][0]["id"], "41");
            // Two pages: the second must be requested and appended.
            let albums = call("fetchArtistAlbums", "41").await.unwrap();
            assert_eq!(albums.as_array().unwrap().len(), 51, "{albums}");
            assert_eq!(albums[50]["name"], "原生测试集 50");
            let tracks = call("fetchAlbumTracks", "9").await.unwrap();
            assert_eq!(tracks[0]["albumId"], "9", "{tracks}");
            assert_eq!(call("fetchArtistIntro", "41").await.unwrap(), "回声实验室简介");
            assert!(call("fetchArtistIntro", "not-an-id").await.is_err());
        }
        // Use a previously registered test device. Device enrollment's encrypted roundtrip is
        // covered by the JS transport test, since the fixture does not own the service RSA key.
        p.settings_repository().set(id, "device", json!({"platform":"lite","dfid":"offline-device","guid":"550e8400-e29b-41d4-a716-446655440000","dev":"abc123","mac":"02:00:00:00:00:00","cookies":{}}), false).unwrap();
        let login = p
            .invoke_provider(id, src, "getQrLogin", &[], None)
            .await
            .unwrap();
        assert_eq!(login["key"], "native-kg-login");
        assert!(
            login["imageDataUrl"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        let signed_in = p
            .invoke_provider(id, src, "checkQrLogin", &[login["key"].clone()], None)
            .await
            .unwrap();
        assert_eq!(signed_in["code"], 4);
        let auth = p
            .invoke_provider(id, src, "checkLogin", &[], None)
            .await
            .unwrap();
        assert_eq!(auth["loggedIn"], true);
        assert_eq!(auth["profile"]["nickname"], "原生酷狗听众");
        let library = p
            .invoke_provider(id, src, "fetchUserLibrary", &[json!(true)], None)
            .await
            .unwrap();
        assert_eq!(library["likedPlaylist"]["id"], "84");
        let tracks = p
            .invoke_provider(
                id,
                src,
                "fetchPlaylistTracks",
                &[json!("84"), json!(true)],
                None,
            )
            .await
            .unwrap();
        let tracks = tracks.as_array().unwrap();
        assert_eq!(tracks.len(), 55);
        assert_eq!(tracks[3]["id"], tracks[54]["id"]);
        for method in ["fetchRecommendSongs", "fetchPersonalFm"] {
            let songs = p.invoke_provider(id, src, method, &[], None).await.unwrap();
            assert_eq!(songs.as_array().unwrap().len(), 3);
            assert_eq!(songs[0]["id"], songs[2]["id"]);
        }
        let discovery = p
            .invoke_provider(
                id,
                src,
                "fetchDiscoveryPlaylists",
                &[json!("Hi-Res"), json!("hot"), json!(12), json!(0)],
                None,
            )
            .await
            .unwrap();
        assert_eq!(discovery["items"][0]["id"], "84");
        let audio = p
            .resolve_recording(id, src, &tracks[3], "lossless", false)
            .await
            .unwrap();
        let crate::mv_media::RecordingSource::Remote { media, .. } = audio else {
            panic!("missing native KuGou audio grant")
        };
        let reader = media.open().await.unwrap();
        let mut header = [0u8; 12];
        assert_eq!(reader.read_at(0, &mut header).await.unwrap(), 12);
        assert_eq!(&header[8..], b"WAVE");
        let lyrics = p
            .invoke_provider(id, src, "getLyrics", &[tracks[3].clone()], None)
            .await
            .unwrap();
        assert!(
            lyrics["wordLyrics"]
                .as_str()
                .unwrap()
                .contains("<0,500,0>月光")
        );
        assert!(lyrics["lyrics"].as_str().unwrap().contains("月光练习曲"));
        let device = p.settings_repository().get(id, "device").unwrap().unwrap();
        assert_eq!(device["cookies"]["KUGOU_API_PLATFORM"], "lite");
        assert!(
            !device["cookies"]["KUGOU_API_MID"]
                .as_str()
                .unwrap()
                .is_empty()
        );
        p.invoke_provider(id, src, "logout", &[], None)
            .await
            .unwrap();
        assert_eq!(
            p.invoke_provider(id, src, "checkLogin", &[], None)
                .await
                .unwrap()["loggedIn"],
            false
        );
        assert!(
            p.resolve_recording(id, src, &tracks[3], "standard", false)
                .await
                .unwrap_err()
                .to_string()
                .contains("登录")
        );
        // The original advanced setting chooses a real local server, rather than being
        // retained but ignored by the native adapter.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let job = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut bytes = [0; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut bytes).await.unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&bytes[..n]);
            }
            assert!(String::from_utf8_lossy(&request).starts_with("GET /top/playlist?"));
            let body=json!({"status":1,"data":{"special_list":[{"specialid":"local-84","specialname":"自部署歌单"}],"total":1,"has_next":0}}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        p.invoke_command(
            id,
            "kugou.settings",
            &[json!({"disclaimer":"kugoumusic-v1","apiBaseUrl":base})],
        )
        .await
        .unwrap();
        let form = p
            .invoke_command(id, "kugou.settings", &[json!({"source":"settingsPanel"})])
            .await
            .unwrap();
        assert_eq!(form["fields"][0]["value"], base);
        let lists = p
            .invoke_provider(id, src, "fetchRecommendPlaylists", &[], None)
            .await
            .unwrap();
        assert_eq!(lists[0]["name"], "自部署歌单");
        job.await.unwrap();
        p.invoke_command(
            id,
            "kugou.settings",
            &[json!({"disclaimer":"kugoumusic-v1","apiBaseUrl":""})],
        )
        .await
        .unwrap();
        let lists = p
            .invoke_provider(id, src, "fetchRecommendPlaylists", &[], None)
            .await
            .unwrap();
        assert_eq!(lists[0]["name"], "Hi-Res 原生测试集 1");
        p.shutdown_all().await;
    }
    #[test]
    fn media_policy_keeps_cookies_off_cdn_and_api_scope_exact() {
        use super::Provider;
        use url::Url;
        assert!(Provider::Kugou.api(&Url::parse("https://gateway.kugou.com/v5/url").unwrap()));
        assert!(
            !Provider::Kugou
                .api(&Url::parse("https://gateway.kugou.com/not-a-provider-route").unwrap())
        );
        assert!(Provider::Kugou.media(&Url::parse("https://fsdc.kugou.com/audio.flac").unwrap()));
        assert!(
            !Provider::Kugou.credentials(&Url::parse("https://fsdc.kugou.com/audio.flac").unwrap())
        );
        assert!(
            !Provider::Kugou
                .media(&Url::parse("https://kugou.com.example.org/audio.flac").unwrap())
        );
        // Some KuGou CDN hosts serve no valid certificate; only this provider may read them plainly.
        let plain = Url::parse("http://fs.youthandroid.kugou.com/audio.mp3").unwrap();
        assert!(Provider::Kugou.media(&plain));
        assert!(!Provider::Kugou.credentials(&plain) && !Provider::Kugou.api(&plain));
        for denied in [
            "http://fs.youthandroid.kugou.com:8080/audio.mp3",
            "http://user:pass@fs.youthandroid.kugou.com/audio.mp3",
            "http://kugou.com.example.org/audio.mp3",
        ] {
            assert!(!Provider::Kugou.media(&Url::parse(denied).unwrap()), "{denied}");
        }
        let plain = Url::parse("http://dl.stream.qqmusic.qq.com/audio.mp3").unwrap();
        assert!(!Provider::QqMusic.media(&plain) && !Provider::QqMusic.credentials(&plain));
        assert!(super::decode_krc("bm90LWtyYw==").is_err());
    }
}
