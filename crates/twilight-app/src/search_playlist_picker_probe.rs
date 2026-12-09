//! Search -> owned NetEase playlist. The upstream is loopback-only; the bundled provider,
//! its session checks, account-bound write and target ownership checks stay production code.
use super::*;
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::OnceLock,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::twilight_plugins::{
    INTERNAL_NCM_PLUGIN_ID as PLUGIN, NcmGatewayConfig,
    proxy::{ProxyConfig, ProxyMode},
};

static MUTATIONS: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();

pub(crate) fn configure(
    cfg: &mut twilight_core::TwilightRuntimeConfig,
    root: &Path,
    io: &tokio::runtime::Runtime,
) -> anyhow::Result<()> {
    let server = io.block_on(TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))?;
    let url = format!("http://{}", server.local_addr()?);
    io.spawn(async move {
        while let Ok((mut sock,_))=server.accept().await {
            tokio::spawn(async move{
                let mut raw=vec![];let mut tmp=[0u8;2048];
                let header=loop {
                    if let Some(n)=raw.windows(4).position(|w|w==b"\r\n\r\n"){break n+4;}
                    let n=sock.read(&mut tmp).await.unwrap_or(0);if n==0||raw.len()>65536{return;}raw.extend_from_slice(&tmp[..n]);
                };
                let head=String::from_utf8_lossy(&raw[..header]).to_lowercase();let path=head.split_whitespace().nth(1).unwrap_or("");
                let size=head.lines().find_map(|s|s.strip_prefix("content-length: ")).and_then(|s|s.parse::<usize>().ok()).unwrap_or(0);
                if size>65536{return}
                while raw.len()<header+size {let n=sock.read(&mut tmp).await.unwrap_or(0);if n==0{return;}raw.extend_from_slice(&tmp[..n]);}
                let mut cookie="";
                let body=if path.contains("/login/qrcode/client/login"){
                    cookie="Set-Cookie: MUSIC_U=search-offline-fixture; Path=/\r\n";json!({"code":803})
                }else if path.contains("/w/nuser/account/get"){
                    json!({"code":200,"profile":{"userId":12,"nickname":"归档账号"}})
                }else if path.contains("/user/playlist"){
                    json!({"code":200,"playlist":[{"id":333,"name":"我的录音","userId":12,"creator":{"userId":12}},{"id":222,"name":"其他人的录音","userId":99,"creator":{"userId":99}}]})
                }else if path.starts_with("/eapi/playlist/manipulate/tracks"){
                    let p=std::str::from_utf8(&raw[header..header+size]).ok().and_then(|body|body.strip_prefix("params="))
                        .and_then(|p|twilight_core::twilight_plugins::ncm::crypto::eapi_res_decrypt(p.as_bytes()).ok())
                        .and_then(|s|String::from_utf8(s).ok()).and_then(|s|s.split("-36cd479b6b5-").nth(1).and_then(|s|serde_json::from_str::<Value>(s).ok()));
                    let Some(p)=p else{return;};MUTATIONS.get_or_init(Default::default).lock().unwrap().push(p);json!({"code":200})
                }else{json!({"code":200})}.to_string();
                let _=sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{cookie}Connection: close\r\n\r\n{body}",body.len()).as_bytes()).await;
            });
        }
    });
    let bundled = root.join("bundled");
    let dest = bundled.join(PLUGIN);
    fs::create_dir_all(&dest)?;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
    for f in ["plugin.json", "index.mjs"] {
        fs::copy(src.join(f), dest.join(f))?;
    }
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.auto_activate_bundled_providers = true;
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
    Ok(())
}
pub(super) async fn seed(rt: &TwilightRuntime, profile: &Path) -> anyhow::Result<()> {
    rt.app()
        .update_settings(|s| s.streaming_active_provider = "ncm".into())?;
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "search-editor-song".into(),
            file_path: profile
                .join("music/editor.wav")
                .to_string_lossy()
                .into_owned(),
            source: "local".into(),
            title: "Editor Seed".into(),
            artist: "Editor Fixture".into(),
            album: "录音".into(),
            source_payload_json: Some(json!({"ncmSongId":707}).to_string()),
            ..Default::default()
        }],
    )?;
    Ok(())
}
pub(super) async fn run(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    selection_probe::search(h, c, "Editor Seed", 1).await?;
    selection_probe::click(
        h,
        c,
        0,
        Modifiers {
            control: true,
            ..Default::default()
        },
        1,
    )
    .await?;
    let status = |a: &TwilightDesktopApp| {
        a.shared
            .lock()
            .unwrap()
            .streaming
            .search_status
            .can_manage_ncm_playlists
    };
    anyhow::ensure!(
        !h.update(c, |a, _, _| status(a))? && rect(h, "search-batch-playlist", c).is_err(),
        "signed-out playlist editor visible"
    );
    let rt = h.update(c, |a, _, _| a.runtime.as_ref().unwrap().clone())?;
    let login = c.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            rt.initialize_async().await?;
            rt.set_plugin_enabled(PLUGIN, true).await?;
            let result = rt
                .plugin_manager()
                .invoke_provider(PLUGIN, "ncm", "checkQrLogin", &[json!("search-test")], None)
                .await;
            match result {
                Ok(value) => {
                    anyhow::ensure!(
                        value["code"] == 803,
                        "fixture QR was not authorized: {}",
                        value["code"]
                    );
                    let session = rt
                        .plugin_manager()
                        .invoke_provider(PLUGIN, "ncm", "checkLogin", &[], None)
                        .await?;
                    anyhow::ensure!(
                        session["loggedIn"] == true && session["profile"]["userId"] == 12,
                        "fixture session did not resolve account 12"
                    );
                    Ok::<_, anyhow::Error>(())
                }
                Err(e) => {
                    let diag = rt.plugin_manager().worker_diagnostics(Some(PLUGIN)).await;
                    anyhow::bail!("{e}; official provider diagnostics: {diag:?}")
                }
            }
        })
    });
    login.await??;
    for _ in 0..100 {
        draw(h, c)?;
        if h.update(c, |a, _, _| status(a))? {
            break;
        }
        settle(c, 60).await;
    }
    anyhow::ensure!(
        h.update(c, |a, _, _| status(a))?,
        "signed-in NCM account not reflected in search"
    );
    pointer(h, "search-batch-playlist", true, c)?;
    let mut samples = vec![];
    fn motion(c: &mut AsyncApp) -> Option<Value> {
        c.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("search-ncm-dialog-motion")
                .and_then(|s| serde_json::from_str(s).ok())
        })
    }
    for _ in 0..160 {
        draw(h, c)?;
        if let Some(m) = motion(c) {
            let done = m["open"] == true && m["moving"] == false;
            samples.push(m);
            if done {
                break;
            }
        }
        settle(c, 12).await;
    }
    let owned = rect(h, "stream-ncm-target-333", c)?;
    let new_row = rect(h, "stream-ncm-picker-create", c)?;
    let cancel = rect(h, "stream-ncm-cancel", c)?;
    fs::write(
        out.join("picker-geometry.json"),
        serde_json::to_vec_pretty(&json!({"create":new_row,"owned":owned,"cancel":cancel}))?,
    )?;
    anyhow::ensure!(
        (new_row[3] - 61.33).abs() < 2.
            && (owned[3] - 66.22).abs() < 2.
            && (owned[1] - new_row[1] - new_row[3] - 8.).abs() < 1.5,
        "picker rows do not match the source metrics: {new_row:?} {owned:?}"
    );

    anyhow::ensure!(
        rect(h, "stream-ncm-target-222", c).is_err(),
        "unowned target offered"
    );
    h.update(c, |_, w, _| {
        w.render_to_image()?
            .save(out.join("owned-picker.png"))
            .map_err(anyhow::Error::from)
    })??;
    key(h, "escape", c)?;
    for _ in 0..80 {
        draw(h, c)?;
        if let Some(m) = motion(c) {
            let done = m["open"] == false && m["moving"] == false;
            samples.push(m);
            if done {
                break;
            }
        }
        settle(c, 12).await;
    }
    fs::write(
        out.join("dialog-motion.json"),
        serde_json::to_vec_pretty(&samples)?,
    )?;
    for open in [false, true] {
        anyhow::ensure!(
            samples.iter().any(|m| m["open"] == open
                && m["moving"] == true
                && m["grouped"] == true
                && m["pose"][1] == 1.
                && m["pose"][0].as_f64().is_some_and(|a| a > 0. && a < 1.)
                && m["duration"] == 180.),
            "missing grouped 180ms dialog {open}"
        );
    }
    pointer(h, "search-batch-playlist", true, c)?;
    for _ in 0..100 {
        draw(h, c)?;
        if motion(c).is_some_and(|m| m["open"] == true && m["moving"] == false) {
            break;
        }
        settle(c, 20).await;
    }
    settle(c, 150).await;
    pointer(h, "stream-ncm-target-333", true, c)?;
    let writes = || {
        MUTATIONS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .clone()
    };
    for _ in 0..100 {
        if !writes().is_empty() {
            break;
        }
        settle(c, 50).await;
        draw(h, c)?;
    }
    let mut mutations = writes();
    for item in &mut mutations {
        if let Some(obj) = item.as_object_mut() {
            obj.remove("header");
        }
    }
    // The renderer selects numeric IDs. The official SDK serializes decimal strings
    // inside the EAPI trackIds field, and the playlist identifier separately as a string.
    let valid = mutations.len() == 1
        && mutations[0]["pid"] == "333"
        && mutations[0]["op"] == "add"
        && mutations[0]["trackIds"]
            .as_str()
            .and_then(|v| serde_json::from_str::<Vec<String>>(v).ok())
            .as_deref()
            == Some(&["707".to_string()][..]);
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":valid,"signedOutHidden":true,"accountVerified":true,"ownedBounds":owned,"unownedHidden":true,"writes":mutations}),
        )?,
    )?;
    anyhow::ensure!(valid, "unexpected provider writes: {mutations:?}");
    Ok(())
}
