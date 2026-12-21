//! Move only the reviewed package's loopback forwarding into the native media reader.
//! The original plugin still authenticates, signs, searches and negotiates its audio URLs.
//! There is no HTTP server (real or virtual), arbitrary header API, or change to the ESM denylist.
use super::official_transport::Provider;
use crate::{
    PluginError, Result, TwilightPluginManifest, mv_media::GrantedMedia,
    proxy::ProxyAwareHttpClient,
};
use rquickjs::{Ctx, Function};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;

pub(crate) const ID: &str = "com.twilightecho.provider.bilibili";
// Both archives ship the same desktop entry.
const MAIN_DIGEST: &str = "52225d5a1ab85017c23ead9906d3e280e43a03d0ac8d00f54ff8e3233052bd16";
pub(crate) const PINS: &[(&str, &str)] = &[("0.1.18", MAIN_DIGEST), ("0.2.1", MAIN_DIGEST)];
const PREFIX: &str = "twilight-provider-media:";
pub(super) struct Entry {
    pub path: PathBuf,
    pub source: String,
    pub provider: Provider,
}

pub(super) fn between(s: &mut String, from: &str, to: &str, replacement: &str) -> Result<()> {
    let a = s
        .find(from)
        .ok_or_else(|| PluginError::InvalidInput("fixed provider adapter source changed".into()))?;
    let b = a + s[a..].find(to).ok_or_else(|| {
        PluginError::InvalidInput("fixed provider adapter boundary changed".into())
    })?;
    s.replace_range(a..b, replacement);
    Ok(())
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
    between(&mut s, "import { createServer }", "const PROVIDER_ID", "")?;
    between(
        &mut s,
        "  await ensureProxyServer()",
        "async function fetchDashAudioSource",
        "  return globalThis.__twilight_issue_provider_audio(JSON.stringify([progressiveMediaUrl]),cookie || '', BILI_UA);\n}\n\n",
    )?;
    between(
        &mut s,
        "async function createStreamUrl(",
        "async function refreshCidFromView",
        "async function createStreamUrl(source, ids, cookie) { return globalThis.__twilight_issue_provider_audio(JSON.stringify(source.urls),cookie || '', BILI_UA); }\n\n",
    )?;
    between(
        &mut s,
        "async function ensureProxyServer()",
        "function getSetCookieHeaders(",
        "async function createImageProxyUrl(url) {const src=normalizeImageUrl(url);return src ? globalThis.__twilight_bili_image(src) || null : null;}\n\n",
    )?;
    for message in ["请先登录 Bilibili", "Bilibili 登录已失效，请重新登录"] {
        s = s.replace(
            &format!("throw new Error('{message}')"),
            &format!("throw Object.assign(new Error('{message}'),{{name:'UserActionRequired'}})"),
        );
    }
    Ok(Some(Entry {
        path,
        source: s,
        provider: Provider::Bilibili,
    }))
}
pub(crate) fn allows_api(u: &Url) -> bool {
    u.scheme() == "https"
        && u.port_or_known_default() == Some(443)
        && u.username().is_empty()
        && u.password().is_none()
        && matches!(
            u.host_str(),
            Some("api.bilibili.com" | "passport.bilibili.com" | "www.bilibili.com")
        )
}
pub(crate) fn media_host(u: &Url) -> bool {
    if u.scheme() != "https"
        || u.port_or_known_default() != Some(443)
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    ["bilivideo.com", "bilivideo.cn", "szbdyd.com", "hdslb.com"]
        .iter()
        .any(|part| host == *part || host.strip_suffix(part).is_some_and(|v| v.ends_with('.')))
        || host == "upos-hz-mirrorakam.akamaized.net"
}
pub(crate) fn first_party_audio(u: &Url) -> bool {
    u.host_str().is_some_and(|h| {
        ["bilivideo.com", "bilivideo.cn"]
            .iter()
            .any(|p| h == *p || h.strip_suffix(p).is_some_and(|v| v.ends_with('.')))
    })
}
#[derive(Default, Clone)]
pub(super) struct Tickets(Arc<Mutex<VecDeque<(String, Instant, GrantedMedia)>>>);
impl Tickets {
    pub fn install(
        &self,
        c: &Ctx<'_>,
        http: ProxyAwareHttpClient,
        provider: Provider,
    ) -> Result<()> {
        let tickets = self.clone();
        c.globals()
            .set(
                "__twilight_issue_provider_audio",
                Function::new(
                    c.clone(),
                    move |raw: String, cookie: String, ua: String| -> rquickjs::Result<String> {
                        let urls: Vec<String> = serde_json::from_str(&raw).map_err(|_| {
                            rquickjs::Error::new_from_js_message(
                                "JS",
                                "OfficialProvider",
                                "invalid CDN plan",
                            )
                        })?;
                        let media =
                            GrantedMedia::official_audio(&http, provider, &urls, &cookie, &ua)
                                .ok_or_else(|| {
                                    rquickjs::Error::new_from_js_message(
                                        "JS",
                                        "OfficialProvider",
                                        "unapproved provider audio destination",
                                    )
                                })?;
                        let mut store = tickets.0.lock().unwrap();
                        store.retain(|r| r.1.elapsed() < Duration::from_secs(6 * 3600));
                        if store.len() >= 128 {
                            store.pop_front();
                        }
                        let key = format!("{PREFIX}{}", uuid::Uuid::new_v4());
                        store.push_back((key.clone(), Instant::now(), media));
                        Ok(key)
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        if provider == Provider::Kugou {
            return super::official_kugou::install(c);
        }
        if provider == Provider::YoutubeMusic {
            return super::official_youtube::install(c);
        }
        if provider == Provider::QqMusic {
            return super::official_qq::install(c);
        }
        c.globals()
            .set(
                "__twilight_bili_image",
                Function::new(c.clone(), |s: String| {
                    let u = Url::parse(&s).ok().and_then(|mut u| {
                        if u.scheme() == "http" {
                            u.set_scheme("https").ok()?
                        }
                        Some(u)
                    });
                    u.filter(|u| {
                        media_host(u)
                            && u.host_str()
                                .is_some_and(|h| h == "hdslb.com" || h.ends_with(".hdslb.com"))
                    })
                    .map(String::from)
                    .unwrap_or_default()
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))
    }
    pub fn resolve(&self, token: &str) -> Option<GrantedMedia> {
        let store = self.0.lock().ok()?;
        store
            .iter()
            .find(|(key, time, _)| key == token && time.elapsed() < Duration::from_secs(6 * 3600))
            .map(|(_, _, g)| g.clone())
    }
}
pub(crate) fn is_ticket(s: &str) -> bool {
    s.starts_with(PREFIX)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mv_media::RecordingSource,
        ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
        runtime::manager::{PluginManager, PluginManagerConfig},
    };
    use serde_json::json;
    #[tokio::test]
    async fn the_pinned_plugin_searches_enriches_and_plays_without_a_listener() {
        exercise_provider("bilibili-0.1.18").await;
    }
    #[tokio::test]
    async fn market_bilibili_searches_and_plays_without_a_listener() {
        exercise_provider("bilibili-0.2.1").await;
    }
    async fn exercise_provider(package: &str) {
        let temp = tempfile::tempdir().unwrap();
        crate::runtime::official_bili_fixture::install_pinned(
            package,
            &temp.path().join("bundled/bili"),
        )
        .unwrap();
        let http = ProxyAwareHttpClient::new(Default::default())
            .unwrap()
            .with_offline_bili();
        let m = PluginManager::new(
            PluginManagerConfig {
                plugins_dir: temp.path().join("installed"),
                bundled_plugins_dir: Some(temp.path().join("bundled")),
                data_root: temp.path().join("data"),
                state_file: temp.path().join("states.json"),
                host_version: "2.0.3".into(),
                allow_loopback_http: false,
                idle_hibernate_ms: 300_000,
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
                .any(|p| p.id == "bili"
                    && p.plugin_id == ID
                    && p.supported_methods.iter().any(|s| s == "searchSongs"))
        );
        let args = [json!("月光"), json!(20), json!(0)];
        let err = m
            .invoke_provider(ID, "bili", "searchSongs", &args, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("请先登录"), "{err}");
        m.settings_repository().set(ID,"auth",json!({"cookie":"fixture=offline; buvid3=offline","profile":{"userId":7,"nickname":"离线听众"}}),false).unwrap();
        let page = match m
            .invoke_provider(ID, "bili", "searchSongs", &args, None)
            .await
        {
            Ok(v) => v,
            Err(e) => panic!(
                "{e}; provider log: {}",
                m.read_plugin_logs(ID, Some(6000)).await.unwrap().1
            ),
        };
        assert_eq!(page["total"], 1, "{page}");
        let track = &page["items"][0];
        assert!(
            track["title"].as_str().unwrap().contains("第一乐章"),
            "{track}"
        );
        assert_eq!(track["cover"], "https://i0.hdslb.com/fixture-cover.png");
        let resolved = m
            .resolve_recording(ID, "bili", track, "standard", false)
            .await
            .unwrap();
        let RecordingSource::Remote { media, .. } = resolved else {
            panic!("no native grant")
        };
        let r = media.open().await.unwrap();
        let mut head = [0; 12];
        assert_eq!(r.read_at(0, &mut head).await.unwrap(), 12);
        assert_eq!(&head[..4], b"RIFF");
        assert_eq!(&head[8..], b"WAVE");
        let mut tail = [1; 4];
        assert_eq!(r.read_at(88000, &mut tail).await.unwrap(), 4);
        // Two generated 330 Hz PCM samples at byte offset 88000 in this WAV.
        assert_eq!(tail, [0xc1, 0x09, 0x7f, 0x0a]);
        let failure = m
            .invoke_provider(ID, "bili", "searchSongs", &[json!("离线故障")], None)
            .await
            .unwrap_err();
        assert!(failure.to_string().contains("固定测试"), "{failure}");
        m.shutdown_all().await;
    }
    #[test]
    fn boundaries_are_exact_and_only_the_verified_entry_is_adapted() {
        assert!(allows_api(
            &Url::parse("https://api.bilibili.com/x").unwrap()
        ));
        for bad in [
            "https://api.bilibili.com.test/x",
            "https://api.bilibili.com:8080/",
            "http://127.0.0.1/",
            "https://user@passport.bilibili.com/",
        ] {
            assert!(!allows_api(&Url::parse(bad).unwrap()), "{bad}")
        }
        for bad in [
            "http://audio.bilivideo.com/x",
            "https://bilivideo.com.example/x",
            "https://127.0.0.1/x",
            "https://bad-akam.akamaized.net/",
        ] {
            assert!(!media_host(&Url::parse(bad).unwrap()), "{bad}")
        }
        assert!(!first_party_audio(
            &Url::parse("https://cdn.szbdyd.com/x").unwrap()
        ));
        let p = tempfile::tempdir().unwrap();
        let root = p.path().to_path_buf();
        crate::runtime::official_bili_fixture::install_pinned("bilibili-0.1.18", &root).unwrap();
        let m: TwilightPluginManifest =
            serde_json::from_slice(&std::fs::read(root.join("plugin.json")).unwrap()).unwrap();
        let source = entry(&m, &root).unwrap().unwrap().source;
        assert!(!source.contains("createServer("));
        assert!(!source.contains("import { pipeline }"));
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("index.mjs"), "export default {};").unwrap();
        assert!(entry(&m, t.path()).unwrap().is_none());
    }
}
