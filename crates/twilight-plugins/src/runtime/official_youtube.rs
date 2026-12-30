//! Preserve the pinned package's media selection and signature/n transformations.
//! Extracted transforms run in a separate, bounded JS context with no host capabilities.
use super::{
    official_bili::{Entry, between},
    official_transport::Provider,
};
use crate::{PluginError, Result, TwilightPluginManifest};
use rquickjs::{Context, Ctx, Function, Runtime};
use std::{
    path::Path,
    time::{Duration, Instant},
};
pub(crate) const ID: &str = "com.twilightecho.provider.ytmusic";
// The first two archives ship the same desktop entry.
const MAIN_DIGEST: &str = "395d61c1e3d37208b96afa766de3a08e53f70440eaf7b03db3a05ee7bf82f032";
pub(crate) const PINS: &[(&str, &str)] = &[
    ("1.0.5", MAIN_DIGEST),
    ("1.1.1", MAIN_DIGEST),
    ("1.1.2", "27bdbeebd162f594203eebb894d3eb0ca4f8643ba0f692903f308884732eeabf"),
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
        "import { createServer }",
        "const PROVIDER_ID",
        "import {createHash,randomBytes} from 'crypto';\n",
    )?;
    between(
        &mut s,
        "async function renderAccountSettingsPage(",
        "function normalizeCookieInput(",
        concat!(
            include_str!("ytmusic_account_form.mjs"),
            r#"
const renderAccountSettingsPage=makeYouTubeAccountSettings({
  command:SETTINGS_ACCOUNT_COMMAND,normalizeCookieInput,getSapisid,saveCookie,saveOAuthClient,getSettingsHelp,
  async invalidateSessionCaches(){
    await getContext().settings.delete(SETTINGS_INNERTUBE_KEY);
      innertubeConfig=null;playerCache=null;streamUrlCache.clear();playlistTrackCache.clear();
      youtubeHomeGeneration++;
      youtubeHomeRequest=null;
  }
});
"#
        ),
    )?;
    s = s.replace(
        "command: SETTINGS_HELP_COMMAND",
        "command: SETTINGS_ACCOUNT_COMMAND",
    );
    // A settings write changes the account epoch while the first browse is in flight.
    // Keep the transient client configuration in the package's in-memory cache.
    between(
        &mut s,
        "  await saveInnertube(innertubeConfig)",
        "  return innertubeConfig",
        "",
    )?;
    // Use the package's own browse transport, account context and track normalizer.
    between(
        &mut s,
        "      unifiedLibrary: true",
        "    searchSongs,",
        r#"      unifiedLibrary: true,
      streamingHome: { requiresLogin: false },
      streamingSections: [{ id: 'ytm-home', title: 'YouTube Music', icon: 'pi pi-youtube',
        method: 'fetchRecommendSongs', requiresLogin: false }]
    },
    fetchRecommendSongs: () => youtubeHomeRail('songs'),
    fetchRecommendPlaylists: () => youtubeHomeRail('playlists'),
"#,
    )?;
    s.push_str(include_str!("ytmusic_home.mjs"));
    between(
        &mut s,
        "  // Proxy through local server",
        "// ─── Signature Deciphering",
        "  const url=globalThis.__twilight_issue_provider_audio(JSON.stringify([streamUrl]),'',UA);\n  streamUrlCache.set(cacheKey,{url,expiresAt:Date.now()+STREAM_PROXY_TOKEN_TTL_MS});return url;\n}\n\n",
    )?;
    s = s.replace(
        "runInNewContext(code, {}, { timeout: 5000 })",
        "globalThis.__twilight_youtube_transform(code)",
    );
    between(
        &mut s,
        "async function ensureProxyServer()",
        "function defaultHeaders(",
        "",
    )?;
    Ok(Some(Entry {
        path,
        source: s,
        provider: Provider::YoutubeMusic,
    }))
}
pub(super) fn install(c: &Ctx<'_>) -> Result<()> {
    c.globals()
        .set(
            "__twilight_youtube_transform",
            Function::new(c.clone(), |code: String| -> rquickjs::Result<String> {
                transform(&code, Duration::from_secs(5)).map_err(|_| {
                    rquickjs::Error::new_from_js_message(
                        "JS",
                        "YouTube Music",
                        "player transform failed or exceeded its limits",
                    )
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))
}
fn transform(code: &str, timeout: Duration) -> Result<String> {
    if code.len() > 1024 * 1024 {
        return Err(PluginError::InvalidInput(
            "player transform too large".into(),
        ));
    }
    let runtime = Runtime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
    runtime.set_memory_limit(16 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let deadline = Instant::now() + timeout;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&runtime).map_err(|e| PluginError::Runtime(e.to_string()))?;
    context
        .with(|cx| cx.eval::<String, _>(code))
        .map_err(|e| PluginError::Runtime(e.to_string()))
}
#[cfg(test)]
mod tests {
    use crate::{
        mv_media::RecordingSource,
        ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
        proxy::ProxyAwareHttpClient,
        runtime::manager::{PluginManager, PluginManagerConfig},
    };
    use serde_json::json;
    #[tokio::test]
    async fn original_search_direct_media_signature_and_n_transform() {
        for (version, _) in super::PINS {
            check_release(version).await;
        }
    }
    async fn check_release(version: &str) {
        let t = tempfile::tempdir().unwrap();
        super::super::official_bili_fixture::install_pinned(
            &format!("ytmusic-{version}"),
            &t.path().join("bundled/youtube"),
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
        let id = "com.twilightecho.provider.ytmusic";
        p.discover_plugins().await.unwrap();
        p.ensure_plugin_active(id).await.unwrap();
        // Submit an invented account through the actual command and check typed, encrypted storage.
        let command = "ytmusic.accountSettings";
        let form = p
            .invoke_command(id, command, &[json!({"source":"settingsPanel"})])
            .await
            .unwrap();
        assert_eq!(form["fields"][0]["type"], "secret");
        p.invoke_command(
            id,
            command,
            &[json!({"clientId":"offline-client","clientSecret":"test-canary-yt-only"})],
        )
        .await
        .unwrap();
        let account = p
            .settings_repository()
            .get(id, "oauth_client")
            .unwrap()
            .unwrap();
        assert_eq!(account["client_id"], "offline-client");
        assert_eq!(account["client_secret"], "test-canary-yt-only");
        let reopen = p
            .invoke_command(id, command, &[json!({"source":"settingsPanel"})])
            .await
            .unwrap();
        assert!(!reopen.to_string().contains("test-canary"));
        fn check_disk(dir: &std::path::Path) {
            for item in std::fs::read_dir(dir).unwrap().flatten() {
                let path = item.path();
                if path.is_dir() {
                    check_disk(&path)
                } else if path.extension().is_some_and(|e| e == "json") {
                    assert!(
                        !std::fs::read_to_string(path)
                            .unwrap()
                            .contains("test-canary-yt-only")
                    );
                }
            }
        }
        check_disk(t.path());
        let registered = p
            .list_registered_providers()
            .await
            .into_iter()
            .find(|r| r.plugin_id == id)
            .unwrap();
        let source = registered.id;
        let page = p
            .invoke_provider(id, &source, "searchSongs", &[json!("月光")], None)
            .await
            .unwrap();
        assert_eq!(page["items"][0]["title"], "月光练习曲", "{page}");
        let src = p
            .resolve_recording(id, &source, &page["items"][0], "standard", false)
            .await
            .unwrap();
        let RecordingSource::Remote { media, .. } = src else {
            panic!("missing YTM stream")
        };
        let r = media.open().await.unwrap();
        let mut head = [0; 4];
        assert_eq!(r.read_at(0, &mut head).await.unwrap(), 4);
        assert_eq!(&head, b"RIFF");
        let signed = p
            .resolve_recording(
                id,
                &source,
                &json!({"id":"ytm:protectedid","videoId":"protectedid"}),
                "standard",
                false,
            )
            .await
            .unwrap();
        let RecordingSource::Remote { media, .. } = signed else {
            panic!("missing signed YTM stream")
        };
        let reader = media.open().await.unwrap();
        reader.read_at(0, &mut head).await.unwrap();
        assert_eq!(&head, b"RIFF");
        let err = p
            .resolve_recording(
                id,
                &source,
                &json!({"id":"ytm:invalidcipher","videoId":"invalidcipher"}),
                "standard",
                false,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("resolution failed"), "{err}");
        p.shutdown_all().await;
    }
    #[test]
    fn player_transform_has_no_host_access_and_is_interrupted() {
        use std::time::Duration;
        assert_eq!(super::transform("[typeof process,typeof require,typeof fetch,typeof __twilight_native_fetch].join(',')",Duration::from_secs(1)).unwrap(),"undefined,undefined,undefined,undefined");
        assert!(super::transform("while(true){}", Duration::from_millis(20)).is_err());
        assert_eq!(
            super::transform(
                "'next'.split('').reverse().join('')",
                Duration::from_secs(1)
            )
            .unwrap(),
            "txen"
        );
    }
}
