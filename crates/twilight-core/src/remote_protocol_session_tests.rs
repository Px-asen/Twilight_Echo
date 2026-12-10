use super::*;
use crate::TwilightRuntimeConfig;
use std::{path::Path, sync::Arc, time::Duration};
use twilight_plugins::{INTERNAL_NCM_PLUGIN_ID, runtime::manager::PluginIsolationMode};

const COOKIE: &str = "MUSIC_U=synthetic+/=; __csrf=offline-only";

fn bundle(root: &Path, id: &str) {
    let directory = root.join(id);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("plugin.json"),
        json!({
            "id":id,"name":"Isolated session fixture","version":"1.0.0",
            "description":"Synthetic account contract","author":"Tests","license":"MIT",
            "type":["provider"],"main":"index.js","engines":{"twilightEcho":"*"},
            "apiVersion":4,"permissions":["network","settings"]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(directory.join("index.js"), r#"
module.exports = {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: 'ncm', name: 'Synthetic NCM', capabilities: ['login'],
      async checkLogin() {
        await ctx.settings.set('reads', (await ctx.settings.get('reads') || 0) + 1);
        if (await ctx.settings.get('fail')) throw new Error('MUSIC_U=fixture-error-secret');
        const loggedIn = (await ctx.settings.get('signedIn')) === true;
        if (await ctx.settings.get('pause')) {
          await ctx.settings.set('started', true);
          await new Promise(resolve => setTimeout(resolve, 250));
        }
        return { loggedIn, profile: 'private-fixture-profile', cookie: 'do-not-trust-provider-return' };
      },
      async logout() {
        // Deliberately retain the stale cookie to prove signed-out projection.
        await ctx.settings.set('signedIn', false);
        return { loggedIn: false };
      }
    });
  }
};
"#).unwrap();
}

async fn fixture(id: &str) -> (tempfile::TempDir, Arc<TwilightRuntime>) {
    let directory = tempfile::tempdir().unwrap();
    let bundled = directory.path().join("bundled");
    bundle(&bundled, id);
    let mut config = TwilightRuntimeConfig::isolated(directory.path(), None);
    config.bundled_plugins_dir = Some(bundled);
    config.auto_activate_bundled_providers = false;
    let runtime = TwilightRuntime::new(config).unwrap();
    runtime
        .plugin_manager
        .set_isolation_mode(PluginIsolationMode::InProcess);
    runtime.plugin_manager.discover_plugins().await.unwrap();
    let activation = runtime.plugin_manager.ensure_plugin_active(id).await;
    if id == INTERNAL_NCM_PLUGIN_ID {
        activation.unwrap();
    } else {
        assert!(
            activation.is_err(),
            "nonofficial ncm registrations must be rejected"
        );
    }
    let settings = runtime.plugin_manager.settings_repository();
    settings.set(id, "signedIn", json!(true), false).unwrap();
    settings.set(id, "cookie", json!(COOKIE), true).unwrap();
    settings
        .set(id, "profile", json!("unrelated-private-profile"), false)
        .unwrap();
    (directory, runtime)
}

async fn query(
    rt: &TwilightRuntime,
    payload: Value,
    principal: Option<&str>,
    encrypted: bool,
) -> Value {
    let epoch = rt.remote_rpc.lock().epoch.clone();
    rt.handle_remote_protocol(
        super::super::tests::request(
            &epoch,
            "query",
            "providers.session",
            payload,
            "session-query",
        ),
        principal,
        encrypted,
    )
    .await
}

#[tokio::test]
async fn providers_session_rejects_untrusted_transport_and_payload_before_account_reads() {
    let (_directory, rt) = fixture(INTERNAL_NCM_PLUGIN_ID).await;
    for (principal, encrypted) in [(None, true), (Some(""), true), (Some("phone"), false)] {
        let reply = query(&rt, json!({"providerId":"ncm"}), principal, encrypted).await;
        assert_eq!(reply["error"]["code"], "FORBIDDEN");
    }
    for payload in [
        json!({}),
        json!({"providerId":""}),
        json!({"providerId":3}),
        json!({"providerId":"ncm","encrypted":true}),
        json!({"providerId":"ncm","key":"cookie"}),
    ] {
        assert_eq!(
            query(&rt, payload, Some("phone"), true).await["error"]["code"],
            "INVALID_REQUEST"
        );
    }
    assert_eq!(
        query(&rt, json!({"providerId":"other"}), Some("phone"), true).await["error"]["code"],
        "UNSUPPORTED_CAPABILITY"
    );
    assert_eq!(
        rt.plugin_manager
            .settings_repository()
            .get(INTERNAL_NCM_PLUGIN_ID, "reads")
            .unwrap(),
        None
    );
    assert!(query_names().contains(&"providers.session"));
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn providers_session_exports_only_valid_current_official_cookie_and_omits_signed_out_state() {
    let (_directory, rt) = fixture(INTERNAL_NCM_PLUGIN_ID).await;
    let response = query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await;
    assert_eq!(
        response["value"],
        json!({"providerId":"ncm","loggedIn":true,"cookie":COOKIE})
    );
    let snapshot = rt.remote_protocol_snapshot().unwrap().to_string();
    assert!(!snapshot.contains("MUSIC_U") && !snapshot.contains("private-fixture"));
    let settings = rt.plugin_manager.settings_repository();
    for cookie in [
        Value::Null,
        json!(3),
        json!(""),
        json!("MUSIC_U="),
        json!("other=MUSIC_U=spoof"),
        json!("MUSIC_U=bad\r\nInjected: header"),
        json!(format!("MUSIC_U={}", "x".repeat(16000))),
    ] {
        settings
            .set(INTERNAL_NCM_PLUGIN_ID, "cookie", cookie, false)
            .unwrap();
        assert_eq!(
            query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await["value"],
            json!({"providerId":"ncm","loggedIn":false})
        );
    }
    settings
        .set(INTERNAL_NCM_PLUGIN_ID, "cookie", json!(COOKIE), true)
        .unwrap();
    rt.plugin_manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert_eq!(
        query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await["value"],
        json!({"providerId":"ncm","loggedIn":false})
    );
    settings
        .set(INTERNAL_NCM_PLUGIN_ID, "signedIn", json!(true), false)
        .unwrap();
    rt.plugin_manager
        .set_plugin_enabled(INTERNAL_NCM_PLUGIN_ID, false)
        .await
        .unwrap();
    assert_eq!(
        query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await["value"],
        json!({"providerId":"ncm","loggedIn":false})
    );
    rt.shutdown_async().await.unwrap();
    assert!(
        rt.plugin_manager
            .read_ncm_session()
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn providers_session_rejects_nonofficial_registration_and_redacts_provider_errors() {
    let (_directory, rt) = fixture("com.example.nonofficial-session").await;
    assert_eq!(
        query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await["value"],
        json!({"providerId":"ncm","loggedIn":false})
    );
    assert_eq!(
        rt.plugin_manager
            .settings_repository()
            .get("com.example.nonofficial-session", "reads")
            .unwrap(),
        None
    );
    rt.shutdown_async().await.unwrap();
    let (_directory, rt) = fixture(INTERNAL_NCM_PLUGIN_ID).await;
    rt.plugin_manager
        .settings_repository()
        .set(INTERNAL_NCM_PLUGIN_ID, "fail", json!(true), false)
        .unwrap();
    let reply = query(&rt, json!({"providerId":"ncm"}), Some("phone"), true).await;
    assert_eq!(
        reply["error"],
        json!({"code":"FAILED","message":"读取电脑登录态失败"})
    );
    assert!(!reply.to_string().contains("fixture-error-secret"));
    let logs = rt
        .plugin_manager
        .read_plugin_logs(INTERNAL_NCM_PLUGIN_ID, None)
        .await
        .unwrap();
    assert!(!format!("{logs:?}").contains("fixture-error-secret"));
    rt.shutdown_async().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_session_discards_a_login_result_when_the_account_changes() {
    let (_directory, rt) = fixture(INTERNAL_NCM_PLUGIN_ID).await;
    rt.plugin_manager
        .settings_repository()
        .set(INTERNAL_NCM_PLUGIN_ID, "pause", json!(true), false)
        .unwrap();
    let request_rt = rt.clone();
    let request = tokio::spawn(async move {
        query(
            &request_rt,
            json!({"providerId":"ncm"}),
            Some("phone"),
            true,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if rt
                .plugin_manager
                .settings_repository()
                .get(INTERNAL_NCM_PLUGIN_ID, "started")
                .unwrap()
                == Some(json!(true))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    rt.plugin_manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert_eq!(
        request.await.unwrap()["value"],
        json!({"providerId":"ncm","loggedIn":false})
    );
    rt.shutdown_async().await.unwrap();
}

#[cfg(feature = "visual-tests")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_session_uses_paired_tls_and_follows_desktop_logout() {
    let (_directory, rt) = fixture(INTERNAL_NCM_PLUGIN_ID).await;
    let mut client = crate::remote_acceptance::Client::connect(&rt)
        .await
        .unwrap();
    let value = client
        .query("providers.session", json!({"providerId":"ncm"}))
        .await
        .unwrap();
    assert_eq!(
        value,
        json!({"providerId":"ncm","loggedIn":true,"cookie":COOKIE})
    );
    rt.plugin_manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert_eq!(
        client
            .query("providers.session", json!({"providerId":"ncm"}))
            .await
            .unwrap(),
        json!({"providerId":"ncm","loggedIn":false})
    );
    rt.shutdown_async().await.unwrap();
}
