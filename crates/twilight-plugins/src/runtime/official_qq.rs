//! The legacy QR/device path encrypts a short random QIMEI key with the provider's fixed public key.
//! No private keys, user-provided key material, OS crypto store or full Node module are exposed.
use super::official_bili::{Entry, between};
use super::official_transport::Provider;
use crate::{PluginError, QQMUSIC_PLUGIN_ID as ID, Result, TwilightPluginManifest};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rquickjs::{Ctx, Function};
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey};
use std::path::Path;

const LEGACY: &str = "0.3.2";
pub(crate) const PINS: &[(&str, &str)] = &[
    (LEGACY, "4a370494f6f44d27922269ea219f011dd437a46f9ac9132a12470ca5b0abaffe"),
    ("0.4.7", "fda903c59d425393e3cd1d896f4ef777fe57505e555d1aff1cd4eb26167e8090"),
    ("0.4.8", "2f51ed6107d421593482e9154fe443d74611428c05375632773d03fb19d5a548"),
    ("0.4.11", "3d63a4017c105e404527910b974b41be28931e2682c85af402899f75418259f7"),
];
const PEM: &str = include_str!("qqmusic_device_public.pem");
pub(crate) const QR_WSS: &str = "wss://mu.y.qq.com/ws/handshake";
/// Returns true only for the reviewed original entry's exact MQTT handshake. The reserved
/// route also cannot be claimed by a lookalike package falling back to generic networking.
pub(crate) fn qr_socket(
    scope: Option<Provider>,
    raw: &str,
    headers: &[(String, String)],
) -> Result<bool> {
    let reserved = url::Url::parse(raw).ok().is_some_and(|u| {
        u.host_str()
            .is_some_and(|h| h.trim_end_matches('.') == "mu.y.qq.com")
            && u.path() == "/ws/handshake"
    });
    let mqtt =
        matches!(headers,[(k,v)] if k.eq_ignore_ascii_case("sec-websocket-protocol") && v=="mqtt");
    if scope == Some(Provider::QqMusic) && raw == QR_WSS && mqtt {
        return Ok(true);
    }
    if reserved || scope.is_some() {
        return Err(PluginError::Security(
            "未授权此插件的 WebSocket 端点或协议".into(),
        ));
    }
    Ok(false)
}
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
        "import { createServer }",
        "const PROVIDER_ID",
        "import {createCipheriv,createHash,randomBytes} from 'node:crypto';\n",
    )?;
    between(
        &mut s,
        "  const key = publicEncrypt(",
        "  const body = {",
        "  const key=globalThis.__twilight_qq_device_key(cryptKey);\n",
    )?;
    if m.version == LEGACY {
        s = backport_qr_login(s)?;
    } else {
        // The CDN may advertise HTTP. Probe the same HTTPS destination used for playback.
        between(
            &mut s,
            "async function verifyPlayableUrl(",
            "async function resolveDirectUrl(",
            r#"async function verifyPlayableUrl(url, requestContext) {
  if (!url) return false
  try {
    const response = await fetchWithTimeout(url.replace(/^http:/, 'https:'), {
      headers: { Range: 'bytes=0-0' }, signal: requestSignal(requestContext)
    }, 8000)
    await response.body?.cancel()
    return response.status === 200 || response.status === 206
  } catch {
    return false
  }
}

"#,
        )?;
    }
    between(
        &mut s,
        "async function createStreamToken(",
        "async function requireAuth()",
        "async function createStreamToken(entry){ const auth=await requireAuth();return globalThis.__twilight_issue_provider_audio(JSON.stringify([entry.directUrl]),auth.cookie || '',nativeUserAgent(auth.device)); }\n\n",
    )?;
    s = s.replace(
        "throw new Error(CONSENT_ERROR)",
        "throw Object.assign(new Error(CONSENT_ERROR),{name:'UserActionRequired'})",
    );
    Ok(Some(Entry {
        path,
        source: s,
        provider: Provider::QqMusic,
    }))
}

// 0.4.7 and later ship their own QR flow and optional official login. Only patch the legacy entry.
fn backport_qr_login(mut s: String) -> Result<String> {
    between(
        &mut s,
        "function handleNativeQrEvent(",
        "function nativeCredentialValue(",
        "",
    )?;
    between(
        &mut s,
        "function handleNativeQrExchangeFailure(",
        "function clearQrSessions(",
        "",
    )?;
    between(
        &mut s,
        "async function checkQrLogin(",
        "async function createNativeQr(",
        include_str!("qq_qr_login.mjs"),
    )?;
    s = s.replace(
        "JSON.parse(payloadText)",
        "JSON.parse(payloadText, reviveQrNumber)",
    );
    s = s.replacen(
        "throw new Error(`QQ 音乐请求失败（HTTP ${response.status}）`)",
        "throw Object.assign(new Error(`QQ 音乐请求失败（HTTP ${response.status}）`), { httpStatus: response.status })",
        1,
    );
    s = s.replace(
        "throw new Error(`QQ 音乐业务错误 ${Number.isFinite(code) ? code : '未知'}`)",
        "throw Object.assign(new Error(`QQ 音乐业务错误 ${Number.isFinite(code) ? code : '未知'}`), { businessCode: code })",
    );
    Ok(s)
}
pub(super) fn install(c: &Ctx<'_>) -> Result<()> {
    let public = RsaPublicKey::from_public_key_pem(PEM)
        .map_err(|_| PluginError::Runtime("invalid fixed QIMEI key".into()))?;
    c.globals()
        .set(
            "__twilight_qq_device_key",
            Function::new(c.clone(), move |key: String| -> rquickjs::Result<String> {
                if key.len() != 16 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(rquickjs::Error::new_from_js_message(
                        "JS",
                        "QQ Music",
                        "invalid device nonce",
                    ));
                }
                public
                    .encrypt(&mut rand::rngs::OsRng, Pkcs1v15Encrypt, key.as_bytes())
                    .map(|bytes| STANDARD.encode(bytes))
                    .map_err(|_| {
                        rquickjs::Error::new_from_js_message(
                            "JS",
                            "QQ Music",
                            "device encryption failed",
                        )
                    })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))
}
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn quality_probe_is_status_only_and_cannot_forward_credentials() {
        use crate::proxy::SafeFetchOptions;
        let http = ProxyAwareHttpClient::new(Default::default())
            .unwrap()
            .with_offline_bili()
            .with_provider_scope(Provider::QqMusic);
        let url = "https://dl.stream.qqmusic.qq.com/fixture.wav";
        let probe = ("Range".into(), "bytes=0-0".into());
        let options = SafeFetchOptions::default();
        let response = http.get_safe(url, std::slice::from_ref(&probe), options).await.unwrap();
        assert_eq!(response.status, 206);
        assert!(response.body.is_empty() && response.headers.is_empty());
        for headers in [
            vec![],
            vec![("Range".into(), "bytes=0-1".into())],
            vec![probe.clone(), ("Cookie".into(), "fixture=offline".into())],
        ] {
            assert!(matches!(http.get_safe(url, &headers, options).await, Err(PluginError::Security(_))));
        }
        assert!(matches!(
            http.get_safe("https://dl.stream.qqmusic.qq.com.invalid/", &[probe], options).await,
            Err(PluginError::Security(_))
        ));
    }

    #[test]
    fn account_scope_requires_fixed_entry_version_and_existing_network_permission() {
        let p = tempfile::tempdir().unwrap();
        super::super::official_bili_fixture::install_pinned("qqmusic-0.3.2", p.path()).unwrap();
        let m: crate::TwilightPluginManifest =
            serde_json::from_slice(&std::fs::read(p.path().join("plugin.json")).unwrap()).unwrap();
        assert!(super::entry(&m, p.path()).unwrap().is_some());
        let mut newer = m.clone();
        newer.version = "0.3.3".into();
        assert!(super::entry(&newer, p.path()).unwrap().is_none());
        let mut limited = m.clone();
        limited
            .permissions
            .retain(|p| p != &crate::TwilightPluginPermission::Network);
        assert!(super::entry(&limited, p.path()).unwrap().is_none());
        let js = p.path().join("index.mjs");
        let mut bytes = std::fs::read(&js).unwrap();
        bytes.push(b'\n');
        std::fs::write(js, bytes).unwrap();
        assert!(super::entry(&m, p.path()).unwrap().is_none());
    }
    #[test]
    fn account_socket_is_reserved_to_exact_reviewed_package_route_and_protocol() {
        use super::{Provider, QR_WSS, qr_socket};
        let mqtt = vec![("Sec-WebSocket-Protocol".into(), "mqtt".into())];
        assert!(qr_socket(Some(Provider::QqMusic), QR_WSS, &mqtt).unwrap());
        for scope in [
            None,
            Some(Provider::Bilibili),
            Some(Provider::Kugou),
            Some(Provider::YoutubeMusic),
        ] {
            assert!(qr_socket(scope, QR_WSS, &mqtt).is_err());
        }
        for uri in [
            "ws://mu.y.qq.com/ws/handshake",
            "wss://mu.y.qq.com/ws/handshake?new=1",
            "wss://mu.y.qq.com:444/ws/handshake",
            "wss://mu.y.qq.com/ws/elsewhere",
            "wss://example.invalid/ws/handshake",
            "wss://mu.y.qq.com/ws/handshake#x",
            "wss://user@mu.y.qq.com/ws/handshake",
        ] {
            assert!(qr_socket(Some(Provider::QqMusic), uri, &mqtt).is_err());
        }
        assert!(qr_socket(Some(Provider::QqMusic), QR_WSS, &[]).is_err());
        let mut extra = mqtt.clone();
        extra.push(("Cookie".into(), "not-used".into()));
        assert!(qr_socket(Some(Provider::QqMusic), QR_WSS, &extra).is_err());
        assert!(!qr_socket(None, "wss://example.invalid/existing", &[]).unwrap());
    }

    use super::*;
    use crate::{
        ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
        proxy::ProxyAwareHttpClient,
        runtime::manager::{PluginManager, PluginManagerConfig},
    };
    use serde_json::json;
    #[tokio::test]
    async fn the_pinned_qq_plugin_preserves_consent_public_search_and_login_boundaries() {
        exercise_provider("qqmusic-0.3.2").await;
    }
    #[tokio::test]
    async fn market_qq_preserves_consent_search_and_playback() {
        exercise_provider("qqmusic-0.4.7").await;
    }
    async fn exercise_provider(package: &str) {
        let p = tempfile::tempdir().unwrap();
        crate::runtime::official_bili_fixture::install_pinned(
            package,
            &p.path().join("bundled/qq"),
        )
        .unwrap();
        let http = ProxyAwareHttpClient::new(Default::default())
            .unwrap()
            .with_offline_bili();
        let m = PluginManager::new(
            PluginManagerConfig {
                plugins_dir: p.path().join("plugins"),
                bundled_plugins_dir: Some(p.path().join("bundled")),
                data_root: p.path().join("data"),
                state_file: p.path().join("states.json"),
                host_version: "2.0.3".into(),
                allow_loopback_http: false,
                idle_hibernate_ms: 300000,
                official_ncm_login_available: false,
            },
            http.clone(),
            PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
            None,
        );
        let m = m.with_isolation_mode(crate::PluginIsolationMode::InProcess);
        m.discover_plugins().await.unwrap();
        m.ensure_plugin_active(ID).await.unwrap();
        assert!(
            m.list_registered_providers()
                .await
                .iter()
                .any(|p| p.id == "qq")
        );
        let q = [json!("月光"), json!(20), json!(0)];
        assert!(
            m.invoke_provider(ID, "qq", "searchSongs", &q, None)
                .await
                .unwrap_err()
                .to_string()
                .contains("确认")
        );
        m.settings_repository()
            .set(
                ID,
                "disclaimer",
                json!({"disclaimerVersion":"qqmusic-v1"}),
                false,
            )
            .unwrap();
        let page = m
            .invoke_provider(ID, "qq", "searchSongs", &q, None)
            .await
            .unwrap();
        assert_eq!(page["total"], 1);
        assert_eq!(page["items"][0]["title"], "月光练习曲");
        let err = m
            .resolve_recording(ID, "qq", &page["items"][0], "standard", false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("登录"), "{err}");
        let dev = super::super::official_bili_fixture::qq_test_device();
        m.settings_repository()
            .set(ID, "native-device", dev, false)
            .unwrap();
        m.settings_repository()
            .set(
                ID,
                "auth",
                json!({"credential":{"musicid":"90000001","musickey":"offline-only"}}),
                false,
            )
            .unwrap();
        let media = match m
            .resolve_recording(ID, "qq", &page["items"][0], "auto", false)
            .await
        {
            Ok(v) => v,
            Err(e) => panic!(
                "{e}; QQ provider log: {}",
                m.read_plugin_logs(ID, Some(6000)).await.unwrap().1
            ),
        };
        let crate::mv_media::RecordingSource::Remote { media, .. } = media else {
            panic!("no native QQ audio grant")
        };
        let reader = media.open().await.unwrap();
        let mut head = [0; 12];
        reader.read_at(0, &mut head).await.unwrap();
        assert_eq!(&head[8..], b"WAVE");
        m.shutdown_all().await;
    }
}
