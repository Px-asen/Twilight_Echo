use super::*;
use serde_json::{Value, json};
use std::path::Path;
const PLUGIN: &str = "com.twilightecho.provider.ytmusic";

pub(super) async fn exercise(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
) -> anyhow::Result<()> {
    // Submit through the native form rather than pre-populating the plugin's JSON settings.
    for (key, value) in [
        ("clientId", "fixture-desktop"),
        ("clientSecret", "fixture-client-value"),
    ] {
        click(h, &format!("plug-set-field-{key}"), cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let mut stroke = gpui::Keystroke::parse("a")?;
            stroke.key_char = Some(value.into());
            w.dispatch_keystroke(stroke, cx);
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    click(h, "plug-settings-save", cx)?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(h, cx).await?;
        if rt
            .plugin_manager()
            .settings_repository()
            .get(PLUGIN, "oauth_client")?
            .is_some_and(|v| v["client_id"] == "fixture-desktop")
        {
            break;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "YouTube OAuth client was not saved from the native form"
        );
    }
    h.update(cx, |a, _, c| {
        a.handle_plugin_action(PluginAction::ClosePluginModal, c)
    })?;
    async fn rpc(rt: &Arc<TwilightRuntime>, method: &str, args: &[Value]) -> anyhow::Result<Value> {
        Ok(rt
            .plugin_manager()
            .invoke_provider(PLUGIN, "ytm", method, args, None)
            .await?)
    }
    let r = rt.clone();
    let receipt=gpui_tokio::Tokio::spawn(cx,async move {
        let guest=rpc(&r,"checkLogin",&[]).await?;
        anyhow::ensure!(guest["loggedIn"]==false);
        // Use the original package's device flow; never launch an OS browser from hidden acceptance.
        let challenge=rpc(&r,"getQrLogin",&[]).await?;
        anyhow::ensure!(challenge["qrContent"].as_str().is_some_and(|s|s.ends_with("MUSIC-4271")));
        let key=[challenge["key"].clone()];
        let waiting=rpc(&r,"checkQrLogin",&key).await?;
        let success=rpc(&r,"checkQrLogin",&key).await?;
        anyhow::ensure!(waiting["code"]==-2 && success["code"]==0);
        let user=rpc(&r,"checkLogin",&[]).await?;
        anyhow::ensure!(user["loggedIn"]==true && user["profile"]["userId"]=="fixture-account-42","expected fixture OAuth profile, got {user}");
        let private=rpc(&r,"fetchUserLibrary",&[]).await.unwrap_err().to_string();
        anyhow::ensure!(private.contains("Cookie"),"OAuth-only profile incorrectly opened the private library");
        Ok::<_,anyhow::Error>(json!({"waiting":waiting["code"],"authorized":success["code"],"profile":user["profile"]["nickname"],"profileId":user["profile"]["userId"],"privateLibraryRequiresCookie":true}))
    }).await??;
    h.update(cx, |a, _, c| a.show_accounts(Some("ytm".into()), true, c))?;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |a, _, c| {
            a.provider_accounts.read(c).observed()["page"] == "profile"
        })? {
            break;
        }
        anyhow::ensure!(Instant::now() < until, "native YTM profile did not appear");
    }
    snap(h, cx, out, "oauth-profile")?;
    h.update(cx, |a, _, c| {
        a.close_accounts(c);
        a.navigate_to_page(&format!("plugin-page:{PLUGIN}:ytmusic-account"), c);
    })?;
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |_, _, cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("plug-set-field-cookie")
        })? {
            break;
        }
        anyhow::ensure!(Instant::now() < until, "YTM private-library form missing");
    }
    click(h, "plug-set-field-cookie", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut k = gpui::Keystroke::parse("x")?;
        k.key_char = Some("SAPISID=private-library-demo-only".into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    click(h, "plug-settings-save", cx)?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(h, cx).await?;
        if rt
            .plugin_manager()
            .settings_repository()
            .get(PLUGIN, "cookie")?
            .is_some()
        {
            break;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "native account form did not store the synthetic session"
        );
    }
    h.update(cx, |a, _, c| {
        a.handle_plugin_action(PluginAction::ClosePluginModal, c)
    })?;
    let r = rt.clone();
    let lib = gpui_tokio::Tokio::spawn(cx, async move { rpc(&r, "fetchUserLibrary", &[]).await })
        .await??;
    let shelves = lib["playlists"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("private account returned no list"))?;
    anyhow::ensure!(
        shelves
            .iter()
            .any(|v| v["id"] == "PL-local-17" && v["name"] == "窗畔收听札记")
            && shelves.iter().any(|v| v["id"] == "LM"),
        "private shelf did not match its authorized fixture"
    );
    h.update(cx, |a, _, c| a.navigate_to_page("library", c))?;
    let until = Instant::now() + Duration::from_secs(16);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |_, _, c| {
            c.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("stream-card-PL-local-17")
        })? {
            break;
        }
        if Instant::now() >= until {
            snap(h, cx, out, "private-library-failure")?;
            anyhow::bail!("native library did not render the pinned YTM shelf");
        }
    }
    snap(h, cx, out, "private-library")?;
    h.update(cx, |a, _, c| a.show_accounts(Some("ytm".into()), true, c))?;
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { super::super::settings_navigation_probe::size_hidden(hwnd, 1120, 900) })
        .await?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |a, _, c| {
            a.provider_accounts.read(c).observed()["page"] == "profile"
        })? {
            break;
        }
        anyhow::ensure!(Instant::now() < until, "YTM profile missing before logout")
    }
    click(h, "accounts-logout", cx)?;
    frame(h, cx).await?;
    snap(h, cx, out, "confirm-logout")?;
    click(h, "accounts-logout", cx)?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(h, cx).await?;
        if rt
            .plugin_manager()
            .settings_repository()
            .get(PLUGIN, "cookie")?
            .is_none()
            && rt
                .plugin_manager()
                .settings_repository()
                .get(PLUGIN, "oauth_token")?
                .is_none()
        {
            break;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "logout did not clear persisted session"
        );
    }
    let r = rt.clone();
    gpui_tokio::Tokio::spawn(cx, async move {
        anyhow::ensure!(rpc(&r, "checkLogin", &[]).await?["loggedIn"] == false);
        anyhow::ensure!(rpc(&r, "fetchUserLibrary", &[]).await.is_err());
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    snap(h, cx, out, "signed-out")?;
    let mut receipt = receipt;
    receipt["privateLibrary"] = json!({"cookieRequired":true,"returned":shelves.iter().map(|v|json!({"id":v["id"],"label":v["name"]})).collect::<Vec<_>>()});
    receipt["logout"] =
        json!({"cookieCleared":true,"oauthTokenCleared":true,"libraryDeniedAgain":true});
    std::fs::write(
        out.join("oauth-receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    Ok(())
}
