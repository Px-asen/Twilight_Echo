use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::{
    BrowseSelection, TwilightRuntime, TwilightRuntimeConfig,
    ncm_playlists::{Account, Draft, EditKind, TrackProof},
};
use twilight_plugins::{
    INTERNAL_NCM_PLUGIN_ID as PLUGIN, NcmGatewayConfig,
    proxy::{ProxyConfig, ProxyMode},
};
#[derive(Default)]
struct Store {
    created: usize,
    adds: usize,
    failure: bool,
    owned_removed: bool,
    unsubscribed: bool,
    invert: bool,
    deleted: Vec<String>,
    mutations: Vec<(String, Value)>,
    account: u64,
    discovery_reads: usize,
    sections: sections::Upstream,
}
fn decode_mutation(body: &[u8], route: &str) -> Value {
    let params = std::str::from_utf8(body)
        .unwrap()
        .strip_prefix("params=")
        .unwrap();
    let plain = twilight_plugins::ncm::crypto::eapi_res_decrypt(params.as_bytes()).unwrap();
    let plain = std::str::from_utf8(&plain).unwrap();
    let mut parts = plain.split("-36cd479b6b5-");
    assert_eq!(parts.next(), Some(route));
    let data = serde_json::from_str(parts.next().unwrap()).unwrap();
    assert!(parts.next().is_some());
    data
}
async fn mock() -> (String, Arc<Mutex<Store>>, tokio::task::JoinHandle<()>) {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", tcp.local_addr().unwrap());
    let state = Arc::new(Mutex::new(Store::default()));
    let copy = state.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = tcp.accept().await {
            let state = copy.clone();
            tokio::spawn(async move {
                let mut raw = vec![];
                let mut buf = [0; 2048];
                let h = loop {
                    if let Some(i) = raw.windows(4).position(|b| b == b"\r\n\r\n") {
                        break i + 4;
                    }
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 || raw.len() > 65536 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                };
                let header = String::from_utf8_lossy(&raw[..h]).to_string();
                let size = header
                    .to_ascii_lowercase()
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                while raw.len() < h + size {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let path = header.split_whitespace().nth(1).unwrap();
                let mut extra = "";
                let out={let mut store=state.lock().unwrap();
            if let Some(reply)=sections::respond(&mut store.sections,path,&raw[h..h+size]){reply}
            else if path.contains("/login/qrcode/client/login"){extra="Set-Cookie: MUSIC_U=fixture-playlists; Path=/\r\n";json!({"code":803})}
            else if path.contains("/w/nuser/account/get"){json!({"code":200,"profile":{"userId":store.account.max(12),"nickname":"录音室","signature":"","follows":0}})}
            else if path.contains("/discovery/recommend/songs"){let rows=(1..=401).chain(std::iter::once(17)).map(|i|json!({"id":i,"name":format!("音轨{i}"),"ar":[{"name":"录音棚"}],"dt":120000})).collect::<Vec<_>>();json!({"code":200,"data":{"dailySongs":rows}})}
            else if path.starts_with("/weapi/playlist/list"){store.discovery_reads+=1;json!({"code":200,"total":31,"more":false,"playlists":[{"id":444,"name":"下一页歌单","creator":{"userId":22},"trackCount":42}]})}
            else if path.contains("/user/playlist"){let mut lists=vec![json!({"id":111,"name":"喜欢的音乐","specialType":5,"userId":12})];if !store.unsubscribed{lists.push(json!({"id":222,"name":"收藏的","userId":31,"creator":{"userId":31}}));}
                if store.created>0&&!store.owned_removed{let owner=if store.invert{31}else{12};lists.push(json!({"id":333,"name":"海湾录音","creator":{"userId":owner},"userId":owner}));}json!({"code":200,"playlist":lists})}
            else if path.starts_with("/weapi/playlist/create"){store.created+=1;json!({"code":200,"playlist":{"id":333,"name":"海湾录音","userId":12}})}
            else if path.starts_with("/eapi/playlist/manipulate/tracks"){let p=decode_mutation(&raw[h..h+size],"/api/playlist/manipulate/tracks");store.mutations.push(("tracks".into(),p));store.adds+=1;if store.failure&&store.adds==2{json!({"code":403,"msg":"本批暂时无法写入"})}else{json!({"code":200})}}
            else if path.starts_with("/weapi/playlist/remove"){store.deleted.push("delete".into());store.owned_removed=true;json!({"code":200})}
            else if path.starts_with("/eapi/playlist/unsubscribe"){let p=decode_mutation(&raw[h..h+size],"/api/playlist/unsubscribe");store.mutations.push(("unsubscribe".into(),p));store.deleted.push("unsubscribe".into());store.unsubscribed=true;json!({"code":200})}
            else{json!({"code":200})}
        }.to_string();
                let _=sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{out}",out.len()).as_bytes()).await;
            });
        }
    });
    (url, state, task)
}
#[path="ncm_playlist_edits/sections.rs"] mod sections;
async fn runtime(tmp:&tempfile::TempDir,url:String)->Arc<TwilightRuntime> {
    let bundled = tmp.path().join("bundled");
    let d = bundled.join(PLUGIN);
    fs::create_dir_all(&d).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
    for name in ["plugin.json", "index.mjs"] {
        fs::copy(src.join(name), d.join(name)).unwrap();
    }
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("app"), None);
    cfg.auto_activate_bundled_providers = true;
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    });
    cfg.ncm_gateway_config = NcmGatewayConfig {
        domain: url.clone(),
        api_domain: url.clone(),
        xeapi_domain: url.clone(),
        clientlog_domain: url.clone(),
        nos_upload_domain: url,
        allow_loopback_http: true,
        ..Default::default()
    };
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(PLUGIN, true).await.unwrap();
    rt
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_ncm_creator_retries_only_missing_batches_and_guards_ownership() {
    let tmp = tempfile::tempdir().unwrap();
    let (url,state,http)=mock().await;
    let rt=runtime(&tmp,url).await;
    assert!(Account::capture(&rt, &json!(12)).await.is_err());
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "checkQrLogin", &[json!("test")], None)
        .await
        .unwrap();
    assert!(Account::capture(&rt, &json!(31)).await.is_err());
    let account = Account::capture(&rt, &json!(12)).await.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut seeds = (1..=401)
        .map(|i| json!({"ncmSongId":i}))
        .collect::<Vec<_>>();
    seeds.extend([
        json!({"ncmSongId":17}),
        json!({"ncmSongId":0}),
        json!({"id":"local-x"}),
    ]);
    let page = rt
        .open_provider_browse(
            json!({"providerId":"ncm","method":"fetchRecommendSongs","args":[]}),
            &cancel,
        )
        .await
        .unwrap();
    let mut selection = BrowseSelection {
        row: 238,
        track_id: "ncm:239".into(),
        order: json!({}),
        ranges: std::iter::once(0..402).collect(),
    };
    let proof = TrackProof::from_browse(&rt, &page.scope, &selection, &account, &cancel)
        .await
        .unwrap();
    assert_eq!(proof.count(), 401);
    selection.track_id = "ncm:1".into();
    assert!(
        TrackProof::from_browse(&rt, &page.scope, &selection, &account, &cancel)
            .await
            .is_err()
    );
    rt.close_provider_browse(&page.scope).await.unwrap();
    let origin = proof.clone();
    let scope_id = page.scope.id.clone();
    let mut draft = Draft::new(account.clone(), EditKind::Create, proof, None).unwrap();
    assert_eq!(draft.count(), 401);
    assert!(draft.submit(&rt, "", &cancel).await.is_err());
    assert!(draft.submit(&rt, &"a".repeat(51), &cancel).await.is_err());
    assert_eq!(state.lock().unwrap().created, 0);
    state.lock().unwrap().failure = true;
    assert!(draft.submit(&rt, " 海湾录音 ", &cancel).await.is_err());
    assert_eq!(draft.target(), Some(333));
    assert_eq!(draft.acknowledged, 200);
    assert_eq!(state.lock().unwrap().created, 1);
    draft.submit(&rt, "海湾录音", &cancel).await.unwrap();
    assert_eq!(draft.acknowledged, 401);
    assert!(
        account
            .refresh_discovery(
                &rt,
                &origin,
                "other-browse",
                twilight_core::DiscoveryKind::Discover,
                cancel.clone()
            )
            .await
            .is_err()
    );
    let fresh = account
        .refresh_discovery(
            &rt,
            &origin,
            &scope_id,
            twilight_core::DiscoveryKind::Discover,
            cancel.clone(),
        )
        .await
        .unwrap();
    let opened = rt
        .open_discovery_section(
            &fresh,
            &[json!({"id":"ncm:19","ncmSongId":19,"source":"ncm","title":"验收","duration":30})],
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(opened.items[0]["id"], "ncm:19");
    rt.close_provider_browse(&opened.scope).await.unwrap();
    let next = rt
        .discovery_page(&fresh, "全部", false, false, 30, &cancel)
        .await
        .unwrap();
    assert_eq!(next.offset, 30);
    assert_eq!(next.items[0]["name"], "下一页歌单");
    assert_eq!(state.lock().unwrap().discovery_reads, 1);
    {
        let s = state.lock().unwrap();
        assert_eq!((s.created, s.adds), (1, 4));
    }
    let records = rt
        .plugin_manager()
        .settings_repository()
        .get(PLUGIN, "providerWriteIdempotency")
        .unwrap()
        .unwrap();
    let ack = records["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["scope"] == "addTracksToPlaylist")
        .map(|e| serde_json::from_str::<Value>(e["fingerprint"].as_str().unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ack.len(), 3);
    assert_eq!(ack[0][1].as_str().unwrap().split(',').count(), 200);
    assert!(ack[1][1].as_str().unwrap().starts_with("201,202,"));
    assert_eq!(ack[2][1], "401");
    let mut on_saved = Draft::new(
        account.clone(),
        EditKind::Add,
        TrackProof::from_tracks(&seeds),
        Some(&json!(222)),
    )
    .unwrap();
    assert!(on_saved.submit(&rt, "", &cancel).await.is_err());
    let mut remove = Draft::new(
        account.clone(),
        EditKind::Remove,
        TrackProof::from_tracks(&seeds[..1]),
        Some(&json!(333)),
    )
    .unwrap();
    remove.submit(&rt, "", &cancel).await.unwrap();
    assert_eq!(remove.acknowledged, 1);
    assert!(
        account
            .remove_playlist(&rt, &json!(111), true, "liked", &cancel)
            .await
            .is_err()
    );
    assert!(
        account
            .remove_playlist(&rt, &json!(222), true, "wrong", &cancel)
            .await
            .is_err()
    );
    state.lock().unwrap().invert = true;
    assert!(
        account
            .remove_playlist(&rt, &json!(333), true, "reassigned", &cancel)
            .await
            .is_err()
    );
    assert!(state.lock().unwrap().deleted.is_empty());
    state.lock().unwrap().invert = false;
    account
        .remove_playlist(&rt, &json!(222), false, "unfollow", &cancel)
        .await
        .unwrap();
    account
        .remove_playlist(&rt, &json!(333), true, "delete", &cancel)
        .await
        .unwrap();
    assert_eq!(state.lock().unwrap().deleted, ["unsubscribe", "delete"]);
    {
        let st = state.lock().unwrap();
        let calls = st
            .mutations
            .iter()
            .filter(|(method, _)| method == "tracks")
            .map(|(_, p)| p)
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 5);
        let ids = |p: &Value| {
            serde_json::from_str::<Vec<String>>(p["trackIds"].as_str().unwrap()).unwrap()
        };
        assert!(calls.iter().all(|p| p["pid"] == "333"));
        assert_eq!(calls[0]["op"], "add");
        assert_eq!(
            ids(calls[0]),
            (1..=200).map(|i| i.to_string()).collect::<Vec<_>>()
        );
        assert_eq!(ids(calls[1]), ids(calls[2]));
        assert_eq!(ids(calls[3]), ["401"]);
        assert_eq!(calls[4]["op"], "del");
        assert_eq!(ids(calls[4]), ["1"]);
        let unsubscribe = st
            .mutations
            .iter()
            .find(|(k, _)| k == "unsubscribe")
            .unwrap();
        assert_eq!(unsubscribe.1["id"], "222");
    }
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert!(
        account
            .refresh_discovery(
                &rt,
                &origin,
                &scope_id,
                twilight_core::DiscoveryKind::Discover,
                cancel.clone()
            )
            .await
            .is_err()
    );
    rt.plugin_manager()
        .invoke_provider(
            PLUGIN,
            "ncm",
            "checkQrLogin",
            &[json!("relogin-same-user")],
            None,
        )
        .await
        .unwrap();
    let replacement = Account::capture(&rt, &json!(12)).await.unwrap();
    assert_ne!(replacement, account);
    assert!(
        replacement
            .refresh_discovery(
                &rt,
                &origin,
                &scope_id,
                twilight_core::DiscoveryKind::Discover,
                cancel.clone()
            )
            .await
            .is_err()
    );
    rt.set_plugin_enabled(PLUGIN, false).await.unwrap();
    rt.set_plugin_enabled(PLUGIN, true).await.unwrap();
    assert!(
        replacement
            .refresh_discovery(
                &rt,
                &origin,
                &scope_id,
                twilight_core::DiscoveryKind::Discover,
                cancel.clone()
            )
            .await
            .is_err()
    );
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "logout", &[], None)
        .await
        .unwrap();
    state.lock().unwrap().account = 34;
    rt.plugin_manager()
        .invoke_provider(
            PLUGIN,
            "ncm",
            "checkQrLogin",
            &[json!("a-new-account")],
            None,
        )
        .await
        .unwrap();
    let b = Account::capture(&rt, &json!(34)).await.unwrap();
    assert!(
        b.refresh_discovery(
            &rt,
            &origin,
            &scope_id,
            twilight_core::DiscoveryKind::Discover,
            cancel.clone()
        )
        .await
        .is_err()
    );
    assert!(
        rt.discovery_page(&fresh, "全部", false, false, 30, &cancel)
            .await
            .is_err()
    );
    assert_eq!(state.lock().unwrap().discovery_reads, 1);
    let mut stale = Draft::new(account, EditKind::Create, TrackProof::default(), None).unwrap();
    assert!(stale.submit(&rt, "不应创建", &cancel).await.is_err());
    assert_eq!(state.lock().unwrap().created, 1);
    cancel.store(true, Ordering::Release);
    http.abort();
    rt.shutdown_async().await.unwrap();
}
