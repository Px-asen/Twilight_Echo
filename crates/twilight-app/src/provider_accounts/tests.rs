use super::*;
use backend::{Result as LoginResult, *};
use std::fs;
use twilight_core::TwilightRuntimeConfig;

#[test]
fn account_profile_preserves_official_id_and_avatar_aliases() {
    let session = Session::parse(&json!({"loggedIn":true,"profile":{
        "nickname":"酷狗听众","id":"713","avatar":"https://example.test/kugou.png"
    }})).unwrap();
    let p = session.profile.unwrap();
    assert_eq!(p.uid.as_deref(), Some("713"));
    assert_eq!(p.avatar.as_deref(), Some("https://example.test/kugou.png"));
    let session = Session::parse(&json!({"loggedIn":true,"profile":{
        "userId":42,"id":"legacy","avatarUrl":"https://example.test/current.png","avatar":"https://example.test/legacy.png"
    }})).unwrap();
    let p = session.profile.unwrap();
    assert_eq!(p.uid.as_deref(), Some("42"));
    assert_eq!(p.avatar.as_deref(), Some("https://example.test/current.png"));
}

#[test]
fn webview_fallback_is_specific_to_the_bundled_qr_flow_and_hresult() {
    assert!(missing_webview_interface("不支持此接口 (0x80004002)"));
    assert!(missing_webview_interface("No such interface supported (0x80004002)"));
    for error in ["登录已取消", "登录超时", "未返回有效 Cookie", "拒绝访问。 (0x80070005)"] {
        assert!(!missing_webview_interface(error));
    }
    let mut provider: Provider = serde_json::from_value(json!({
        "id":"ncm", "name":"NetEase Cloud Music",
        "pluginId":twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID,
        "capabilities":["login"], "supportedMethods":["getQrLogin", "checkQrLogin"]
    })).unwrap();
    assert!(ncm_qr_available(&provider));
    provider.supported_methods.pop();
    assert!(!ncm_qr_available(&provider));
    provider.supported_methods.push("checkQrLogin".into());
    provider.plugin_id = "com.example.other".into();
    assert!(!ncm_qr_available(&provider));
}

#[test]
fn protocol_errors_and_browser_destinations() {
    assert_eq!(scan(&json!({"code":801}), None), Ok(Scan::Waiting));
    assert_eq!(scan(&json!({"code":802}), None), Ok(Scan::Scanned));
    assert_eq!(scan(&json!({"code":800}), None), Ok(Scan::Expired));
    assert_eq!(scan(&json!({"code":803}), None), Ok(Scan::Success));
    assert_eq!(scan(&json!({"code":499}), None), Ok(Scan::Unknown));
    assert_eq!(
        scan(&json!({"code":502,"message":"请稍后重试"}), None),
        Err("请稍后重试".into())
    );
    assert!(scan(&json!({}), None).is_err());
    assert!(safe_auth_url(
        "https://music.example.test/authorize?k=synthetic"
    ));
    for url in [
        "file:///c:/x",
        "http://music.example.test",
        "https://foo:bar@music.example.test",
        "https://music.example.test/\r\na",
    ] {
        assert!(!safe_auth_url(url));
    }
    // Self-hosted servers may legitimately be on a user's private LAN.
    assert!(server_url_valid("http://192.168.0.8:8096/jellyfin"));
    assert!(!server_url_valid("not a server"));
}
#[test]
fn transient_and_profile_secrets_stay_out_of_the_shell_state() {
    let mut a = Accounts::new(None, Arc::new(|_| ()));
    assert_eq!(a.account_button_hint(), "流媒体登录");
    a.title_provider = Some("Harbor Server".into());
    assert_eq!(a.account_button_hint(), "Harbor Server登录");
    a.title_badge = Some(("Harbor Listener".into(), None));
    assert_eq!(a.account_button_hint(), "Harbor Listener");
    assert_eq!(a.account_badge(), Some(("Harbor Listener".into(), None)));
    a.active = true;
    a.stage = Stage::Server;
    a.fields[2] = "secret-demo".into();
    a.qr = Some(Qr {
        key: "demo-qr-challenge".into(),
        image: None,
        auth_url: Some("https://example.test/?key=demo-device".into()),
    });
    a.error = "demo-error-with-private-service-context".into();
    assert!(!a.observed().to_string().contains("demo"));
    a.reset_account();
    assert!(a.fields.iter().all(String::is_empty));
    assert!(a.qr.is_none());
    assert!(a.error.is_empty());
}
#[cfg(feature="visual-tests")]
fn waiting_card(id: &str) -> Card {
    let provider = serde_json::from_value(json!({"id":id,"name":id,"pluginId":format!("com.example.{id}"),
        "capabilities":["login"],"supportedMethods":["checkLogin","getQrLogin"]})).unwrap();
    Card { provider, state: Ok(Session::default()), checking: true }
}
#[cfg(feature="visual-tests")]
#[gpui::test]
fn an_answered_source_opens_while_another_is_still_checking(cx: &mut gpui::TestAppContext) {
    let page = cx.new(|_| {
        let mut a = Accounts::new(None, Arc::new(|_| ()));
        a.active = true;
        a.stage = Stage::Loading;
        a
    });
    let cards = || vec![waiting_card("slow"), waiting_card("qq")];
    let answered = || Card { checking: false, state: Ok(Session { logged_in: true, profile: None }), ..waiting_card("qq") };
    page.update(cx, |a, cx| {
        a.show_answer(Progress::Found(cards()), Some("qq"), false, cx);
        assert_eq!(a.stage, Stage::Loading);
        a.show_answer(Progress::Checked(answered()), Some("qq"), false, cx);
        assert_eq!((a.stage, a.selected.as_deref()), (Stage::Profile, Some("qq")));

        // Without a requested source the list opens at once; a source still checking opens later.
        a.reset_account();
        a.cards.clear();
        a.stage = Stage::Loading;
        a.show_answer(Progress::Found(cards()), None, false, cx);
        assert_eq!(a.stage, Stage::List);
        a.select("qq", cx);
        assert_eq!(a.stage, Stage::Loading);
        a.show_answer(Progress::Checked(answered()), None, false, cx);
        assert_eq!(a.stage, Stage::Profile);

        // The closing summary must not undo an answer that is already on screen.
        a.merge_cards(cards());
        assert!(a.card().unwrap().state.as_ref().unwrap().logged_in);
        assert!(a.cards[0].checking);
    });
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn isolated_installed_plugin_account_lifecycle() -> LoginResult<()> {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("installed");
    let dir = plugins.join("com.example.harbor-accounts");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"),json!({"id":"com.example.harbor-accounts","version":"1.0.0","name":"Harbor Accounts","description":"isolated account test","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(dir.join("index.mjs"), include_str!("fixture.mjs")).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.harbor-accounts", true)
        .await
        .unwrap();
    let cards = discover(rt.clone(), Arc::default()).await?;
    assert_eq!(cards.len(), 5);
    assert!(cards.iter().all(|c| !c.state.as_ref().unwrap().logged_in));
    let card = |id: &str| {
        cards
            .iter()
            .find(|c| c.provider.id == id)
            .unwrap()
            .provider
            .clone()
    };
    let srv = card("harbor-server");
    assert!(!settings_only(&srv));
    assert!(settings_only(&card("harbor-config")));
    assert!(!supports(&srv, "getQrLogin"));
    let bad = server(
        &rt,
        &srv,
        [
            "https://music.example.test/jellyfin".into(),
            "listener".into(),
            "wrong".into(),
        ],
    )
    .await;
    assert_eq!(
        bad.err().as_deref(),
        Some("登录未成功，请检查服务器地址和账号")
    );
    let mut overlay = Accounts::new(Some(rt.clone()), Arc::new(|_| ()));
    overlay.selected = Some(srv.id.clone());
    overlay.cards = cards.clone();
    overlay.active = true;
    overlay.opened_epoch = rt.plugin_manager().provider_epoch();
    assert!(!overlay.auth_changed());
    let s = server(
        &rt,
        &srv,
        [
            "https://music.example.test/jellyfin".into(),
            "listener".into(),
            "demo-only".into(),
        ],
    )
    .await?;
    overlay.store_session(s.clone());
    overlay.reset_account();
    assert!(
        overlay.auth_changed(),
        "back before celebration must refresh the private library"
    );
    let profile = s.profile.unwrap();
    assert_eq!(profile.uid.as_deref(), Some("81023"));
    assert_eq!(profile.followers.as_deref(), Some("34"));
    assert!(session(&rt, &srv).await?.logged_in);
    overlay.selected = Some(srv.id.clone());
    overlay.signed_state_changed = false;
    overlay.opened_epoch = rt.plugin_manager().provider_epoch();
    assert!(!overlay.auth_changed());
    call(&rt, &srv, "logout", &[]).await?;
    overlay.store_session(session(&rt, &srv).await?);
    overlay.reset_account();
    assert!(
        overlay.auth_changed(),
        "returning to the underlying page after logout must evict private collections"
    );
    assert!(!session(&rt, &srv).await?.logged_in);
    let qr = card("harbor-scan");
    let codes = qr.ui.as_ref().unwrap().qr_status_codes.as_ref();
    let tick = |v| scan(&v, codes);
    let q = create_qr(&rt, &qr).await?;
    let bitmap = image::load_from_memory(&q.image.as_ref().unwrap().bytes).unwrap();
    let gray = bitmap.to_luma8();
    assert_eq!(gray.get_pixel(5, 6)[0], 255);
    assert_eq!(
        gray.get_pixel(6, 6)[0],
        0,
        "finder begins after one six-pixel module, not four"
    );
    assert_eq!(bitmap.height(), bitmap.width());
    assert!(bitmap.width() >= 100);
    assert_eq!(
        tick(call(&rt, &qr, "checkQrLogin", &[q.key.into()]).await?)?,
        Scan::Expired
    );
    let key = Value::from(create_qr(&rt, &qr).await?.key);
    let args = std::slice::from_ref(&key);
    assert_eq!(
        tick(call(&rt, &qr, "checkQrLogin", args).await?)?,
        Scan::Scanned
    );
    assert_eq!(
        tick(call(&rt, &qr, "checkQrLogin", &["obsolete".into()]).await?)?,
        Scan::Expired
    );
    assert_eq!(
        tick(call(&rt, &qr, "checkQrLogin", args).await?)?,
        Scan::Success
    );
    assert!(verify(&rt, &qr, None).await?.logged_in);
    call(&rt, &qr, "logout", &[]).await?;
    assert!(official(&rt, &qr, "openOfficialLogin").await?.logged_in);
    assert!(official(&rt, &qr, "getQrLogin").await.is_err());
    let oauth = create_qr(&rt, &card("harbor-device")).await?;
    assert_eq!(
        oauth.auth_url.as_deref(),
        Some("https://music.example.test/activate")
    );
    assert!(oauth.image.is_none());
    let pass = card("harbor-pass");
    let task = {
        let rt = rt.clone();
        let p = pass.clone();
        tokio::spawn(async move { official(&rt, &p, "openOfficialLogin").await })
    };
    tokio::time::sleep(Duration::from_millis(180)).await;
    task.abort();
    let _ = task.await;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let v = call(&rt, &pass, "getProfile", &[]).await.unwrap();
            if v["cancelled"] == true {
                assert_eq!(v["official"], false);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("provider received the cancelled login's AbortSignal");
    assert!(official(&rt, &pass, "openOfficialLogin").await?.logged_in);
    rt.set_plugin_enabled("com.example.harbor-accounts", false)
        .await
        .unwrap();
    assert!(discover(rt.clone(), Arc::default()).await?.is_empty());
    assert!(call(&rt, &pass, "logout", &[]).await.is_err());
    rt.shutdown_async().await.unwrap();
    Ok(())
}

/// This is the shipped JS module, not the fixture above. Only the final native window
/// is replaced so a test authentication never contacts the service or opens a real browser.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bundled_official_login_reaches_native_host_and_cancel_reaches_same_window()
-> LoginResult<()> {
    use std::{future::Future, pin::Pin, sync::atomic::AtomicUsize};
    use tokio::sync::{Notify, oneshot};
    static OPEN: Notify = Notify::const_new();
    static CANCEL: Notify = Notify::const_new();
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    fn window(
        cancel: oneshot::Receiver<()>,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<String, String>> + Send>> {
        Box::pin(async move {
            if COUNT.fetch_add(1, Ordering::AcqRel) == 0 {
                OPEN.notify_one();
                if cancel.await.is_ok() {
                    CANCEL.notify_one();
                }
                Err("测试窗口已关闭".into())
            } else {
                // Deliberately not an authorization token: the real provider must reject it.
                Ok(String::from("not-an-authorized-session"))
            }
        })
    }
    let temp = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    cfg.bundled_plugins_dir =
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins"));
    cfg.official_ncm_login_available = true;
    cfg.official_sign_in = Some(window);
    let nowhere = "http://127.0.0.1:1".to_string();
    cfg.ncm_gateway_config.domain = nowhere.clone();
    cfg.ncm_gateway_config.api_domain = nowhere.clone();
    cfg.ncm_gateway_config.xeapi_domain = nowhere.clone();
    cfg.ncm_gateway_config.clientlog_domain = nowhere.clone();
    cfg.ncm_gateway_config.nos_upload_domain = nowhere;
    cfg.ncm_gateway_config.allow_loopback_http = true;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    let p = discover(rt.clone(), Arc::default())
        .await?
        .into_iter()
        .find(|c| c.provider.id == "ncm")
        .expect("bundled provider")
        .provider;
    assert_eq!(
        p.plugin_id,
        twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID
    );
    let method = extras(&p)
        .find(|a| a.primary)
        .expect("official action is primary in a capable native host")
        .method
        .clone();
    assert_eq!(method, "openOfficialLogin");
    let pending = {
        let r = rt.clone();
        let p = p.clone();
        let m = method.clone();
        tokio::spawn(async move { official(&r, &p, &m).await })
    };
    tokio::time::timeout(Duration::from_secs(3), OPEN.notified())
        .await
        .expect("actual plugin opened the host window");
    pending.abort();
    let _ = pending.await;
    tokio::time::timeout(Duration::from_secs(3), CANCEL.notified())
        .await
        .expect("the host cancellation receiver got the JS AbortSignal");
    assert!(!session(&rt, &p).await?.logged_in);
    let err = official(&rt, &p, &method)
        .await
        .err()
        .expect("original JS must validate the host response");
    assert!(err.contains("网易云官方登录未返回有效 Cookie"), "{err}");
    assert_eq!(COUNT.load(Ordering::Acquire), 2);
    assert!(!session(&rt, &p).await?.logged_in);
    rt.shutdown_async().await.unwrap();
    Ok(())
}
