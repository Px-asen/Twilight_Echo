//! The sole discovered endpoint is the external test's loopback recorder.
//! All subsequent clicks go through the production drawer and runtime.
use super::super::lyrics_settings_probe::click;
use super::*;
use twilight_core::twilight_bridge::{
    CastDeviceInfo, CastProtocol, RemoteHttpServerConfig, RemoteServerMode,
};
use twilight_shell::player_bar::CastDeckBridge;
pub(super) async fn reveal(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..16 {
        frame(h, cx).await?;
        let rect = cx.update(|a| {
            a.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|r| r.first())
                .copied()
        });
        if rect.is_some_and(|r| r[1] > 175. && r[1] + r[3] < 716.) {
            return Ok(());
        }
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(1125.), px(607.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if rect.is_some_and(|r| r[1] < 175.) {
                            220.
                        } else {
                            -220.
                        }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    anyhow::bail!("missing visible {id}")
}
async fn until(
    h: H,
    name: &str,
    predicate: impl Fn(&CastDeckBridge) -> bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..100 {
        frame(h, cx).await?;
        if cx.update(|c| predicate(c.global::<CastDeckBridge>())) {
            return Ok(());
        }
    }
    let m = cx.update(|c| {
        let b = c.global::<CastDeckBridge>();
        format!(
            "target={:?} err={:?} busy={} found={}",
            b.target_name,
            b.error,
            b.busy,
            b.devices.len()
        )
    });
    anyhow::bail!("{name}: {m}")
}
async fn cast_photo(h: H, out: &std::path::Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    settle_pointer(h, cx).await?; // compare idle controls, not the probe pointer’s hover state
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;let b=cx.global::<CastDeckBridge>();
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"target":b.target_name,"found":b.devices.len(),"busy":b.busy,"hasError":b.error.is_some(),"hidden":true}))?)?;Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
async fn received(port: u16, route: &str, cx: &mut AsyncApp) -> anyhow::Result<u64> {
    let path = route.to_string();
    let job = gpui_tokio::Tokio::spawn(cx, async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut conn = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        conn.write_all(
            format!("GET /qa/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await?;
        let mut body = String::new();
        conn.read_to_string(&mut body).await?;
        let line = body
            .lines()
            .find(|l| l.starts_with('{'))
            .ok_or_else(|| anyhow::anyhow!("no receiver readback"))?;
        Ok::<_, anyhow::Error>(
            serde_json::from_str::<serde_json::Value>(line)?["status"]
                .as_u64()
                .unwrap(),
        )
    });
    job.await?
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let url = std::env::var("TWILIGHT_GPUI_CAST_RECEIVER")?;
    anyhow::ensure!(url.starts_with("http://127.0.0.1:"));
    let fail = PathBuf::from(
        std::env::var_os("TWILIGHT_GPUI_CAST_FAIL_FILE")
            .ok_or_else(|| anyhow::anyhow!("missing isolated STOP marker"))?,
    );
    let service = rt.clone();
    let addr = cx
        .update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                service
                    .start_remote_server(RemoteHttpServerConfig {
                        bind_addr: "127.0.0.1:0".parse().unwrap(),
                        server_name: "Cast drawer QA".into(),
                        mode: RemoteServerMode::Full,
                        tls: None,
                        trust_store_path: None,
                        static_root: None,
                        initial_pin: Some("432198".into()),
                    })
                    .await
            })
        })
        .await??;
    let device = CastDeviceInfo {
        usn: "uuid:qa-cast".into(),
        friendly_name: "Studio Renderer".into(),
        manufacturer: "Twilight QA".into(),
        model_name: "Loopback".into(),
        location: url.clone(),
        av_transport_url: Some(url),
        rendering_control_url: None,
        last_seen_at_ms: 0,
        protocol: CastProtocol::Dlna,
        host: None,
        port: None,
    };
    rt.set_loopback_cast_fixture(device)?;
    let track = twilight_core::twilight_db::library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let audio = PathBuf::from(&track.portable_path);
    let library = audio
        .parent()
        .ok_or_else(|| anyhow::anyhow!("fixture missing library root"))?
        .to_string_lossy()
        .into_owned();
    rt.app()
        .update_settings(|s| s.library_folders = vec![library])?;
    let value = json!({"id":"a1","source":"local","title":track.title,"artist":track.artist,"album":track.album,"filePath":track.portable_path,"cueRange":{"startSeconds":1.,"endSeconds":2.5,"virtualPregapSeconds":0.2,"sourcePregapSeconds":0.1,"pregapSeconds":0.2},"duration":1.7,"playlistSourceSnapshot":true});
    let state = rt.app().playback().load_tracks(
        &[queue::QueueInsertItem {
            track_id: "a1".into(),
            snapshot_json: Some(value.to_string()),
        }],
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "library",
        false,
    )?;
    rt.app().playback().seek(0.125)?;
    h.update(cx, |app, _, cx| {
        app.project_playback(rt, &state, cx);
        app.sync_cast_deck_bridge(cx)
    })?;
    frame(h, cx).await?;
    click(h, "pb-hifi", cx)?;
    frame(h, cx).await?;
    click(h, "hifi-tab-tools", cx)?;
    reveal(h, "hifi-cast-device-0", cx).await?;
    cast_photo(h, out, "cast-device", cx).await?;
    click(h, "hifi-cast-device-0", cx)?;
    until(h, "LOAD", |b| !b.busy && b.target_name.is_some(), cx).await?;
    reveal(h, "hifi-cast-stop", cx).await?;
    cast_photo(h, out, "cast-ready", cx).await?;
    fs::write(&fail, b"fail-once")?;
    click(h, "hifi-cast-stop", cx)?;
    until(
        h,
        "STOP rejected",
        |b| !b.busy && b.target_name.is_some() && b.error.is_some(),
        cx,
    )
    .await?;
    cast_photo(h, out, "cast-stop-failed", cx).await?;
    click(h, "hifi-cast-stop", cx)?;
    until(h, "STOP retry", |b| !b.busy && b.target_name.is_none(), cx).await?;
    cast_photo(h, out, "cast-stopped", cx).await?;
    let endpoint = std::env::var("TWILIGHT_GPUI_CAST_RECEIVER")?;
    let port = endpoint
        .strip_prefix("http://127.0.0.1:")
        .and_then(|s| s.split_once('/'))
        .and_then(|(p, _)| p.parse::<u16>().ok())
        .ok_or_else(|| anyhow::anyhow!("loopback port"))?;
    anyhow::ensure!(received(port, "current", cx).await? == 404);
    fs::write(fail.with_file_name("fail-load"), b"uncertain")?;
    reveal(h, "hifi-cast-device-0", cx).await?;
    click(h, "hifi-cast-device-0", cx)?;
    until(h, "unknown LOAD", |b| !b.busy && b.error.is_some(), cx).await?;
    cast_photo(h, out, "cast-load-uncertain", cx).await?;
    anyhow::ensure!(received(port, "failed", cx).await? == 206);
    reveal(h, "hifi-cast-stop", cx).await?;
    click(h, "hifi-cast-stop", cx)?;
    until(
        h,
        "stop unknown LOAD",
        |b| !b.busy && b.target_name.is_none(),
        cx,
    )
    .await?;
    anyhow::ensure!(received(port, "failed", cx).await? == 404);
    reveal(h, "hifi-cast-device-0", cx).await?;
    click(h, "hifi-cast-device-0", cx)?;
    until(
        h,
        "fresh LOAD",
        |b| !b.busy && b.target_name.is_some() && b.error.is_none(),
        cx,
    )
    .await?;
    anyhow::ensure!(
        received(port, "current", cx).await? == 206 && received(port, "failed", cx).await? == 404
    );
    cast_photo(h, out, "cast-load-recovered", cx).await?;
    reveal(h, "hifi-cast-stop", cx).await?;
    click(h, "hifi-cast-stop", cx)?;
    until(h, "final STOP", |b| !b.busy && b.target_name.is_none(), cx).await?;
    anyhow::ensure!(received(port, "current", cx).await? == 404);
    let scratch = rt.app().paths().cache_dir.join("cast-media");
    anyhow::ensure!(fs::read_dir(scratch)?.count() == 0);
    let service = rt.clone();
    let live = cx
        .update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move { service.remote_listener_snapshot().await })
        })
        .await?
        .unwrap();
    anyhow::ensure!(live.full_control);
    fs::write(
        out.join("cast-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"fullServerBefore":addr.to_string(),"fullServerAfter":true,"filesReleased":true,"hidden":true,"failedLoadReadableBeforeStop":206,"failedLoadAfterStop":404,"retryNewMedia":206,"afterFinalStop":404,"scope":"loopback DLNA, isolated Bridge PCM"}),
        )?,
    )?;
    Ok(())
}
