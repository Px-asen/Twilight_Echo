//! Only built with visual-tests: hidden native window, disposable profile, loopback WAV and Bridge PCM.
use super::*;
#[path = "../../twilight-core/tests/fixtures/discovery_audio.rs"]
mod audio;
#[cfg(feature = "official-provider-tests")]
const BILI: &str = "com.twilightecho.provider.bilibili";
#[cfg(feature = "official-provider-tests")]
const YTM: &str = "com.twilightecho.provider.ytmusic";

#[cfg(feature = "official-provider-tests")]
pub(super) fn setup_official(
    cfg: &mut twilight_core::TwilightRuntimeConfig,
    root: &Path,
) -> anyhow::Result<()> {
    use twilight_core::twilight_plugins::runtime::official_bili_fixture::install_pinned;
    let bundled = root.join("bundled");
    install_pinned("bilibili-0.1.18", &bundled.join(BILI))?;
    install_pinned("ytmusic-1.0.5", &bundled.join(YTM))?;
    cfg.offline_bilibili_fixture = true;
    cfg.bundled_plugins_dir = Some(bundled);
    Ok(())
}

#[cfg(feature = "official-provider-tests")]
pub(super) async fn activate_official(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let manager = rt.plugin_manager();
    manager.discover_plugins().await?;
    manager.ensure_plugin_active(BILI).await?;
    manager.ensure_plugin_active(YTM).await?;
    manager.settings_repository().set(BILI, "auth", json!({
        "cookie":"fixture=offline; buvid3=offline; bili_jct=favorite-qa; SESSDATA=offline-bili-qr"
    }), false)?;
    rt.app()
        .update_settings(|s| s.streaming_active_provider = "bili".into())?;
    Ok(())
}

#[cfg(feature = "official-provider-tests")]
pub(super) async fn exercise_official(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    find(h, "od-song-2", cx).await?;
    find(h, "od-list-1", cx).await?;
    async fn shelves(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
        let top = find(h, "od-list-0", cx).await?;
        scroll(h, 64. - top[1], cx).await?;
        let card = find(h, "od-list-0", cx).await?;
        anyhow::ensure!(
            card[1] >= 40. && card[1] + card[3] <= 545.,
            "{name}: {card:?}"
        );
        snapshot(h, out, name, cx)
    }
    shelves(h, out, "bili-favorites", cx).await?;
    click(h, "od-picker", cx).await?;
    click(h, "od-select-ytm", cx).await?;
    find(h, "od-login", cx).await?;
    find(h, "od-song-1", cx).await?;
    find(h, "od-list-0", cx).await?;
    let public = shelves(h, out, "youtube-home", cx).await?;
    anyhow::ensure!(public["controls"]["od-more-library"].is_null());
    let rt = rt.clone();
    gpui_tokio::Tokio::spawn(cx, async move {
        rt.plugin_manager()
            .invoke_command(
                YTM,
                "ytmusic.accountSettings",
                &[json!({"cookie":"SAPISID=private-library-demo-only"})],
            )
            .await
    })
    .await??;
    click(h, "od-refresh", cx).await?;
    find(h, "od-more-library", cx).await?;
    find(h, "od-list-1", cx).await?;
    let library = shelves(h, out, "youtube-library", cx).await?;
    anyhow::ensure!(library["controls"]["od-song-0"].is_null());
    click(h, "od-more-library", cx).await?;
    // The dashboard control is exercised here; the library destination has its
    // own native probe.
    Ok(())
}

pub(super) fn setup(
    cfg: &mut twilight_core::TwilightRuntimeConfig,
    root: &Path,
    io: &tokio::runtime::Runtime,
) -> anyhow::Result<()> {
    let home = root.join("plugins");
    let plugin = home.join("com.example.meridian");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.json"),
        include_str!("../../../scripts/fixtures/discovery-provider/plugin.json"),
    )?;
    fs::write(
        plugin.join("index.mjs"),
        include_str!("../../../scripts/fixtures/discovery-provider/index.mjs"),
    )?;
    let (proxy, _) = io.block_on(audio::serve());
    cfg.proxy = Some(proxy);
    cfg.plugins_dir = Some(home);
    cfg.native_engine = Some(Arc::new(twilight_core::tae::Engine::new()?));
    Ok(())
}
async fn find(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    for _ in 0..48 {
        frame(h, cx).await?;
        if let Some(b) = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(key)
                .and_then(|v| v.first())
                .copied()
        }) {
            return Ok(b);
        }
    }
    anyhow::bail!("not rendered: {key}")
}
async fn scroll(h: H, delta: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(810.), px(480.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn click(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..10 {
        let b = find(h, key, cx).await?;
        let y = b[1] + 0.5 * b[3];
        if (54. ..595.).contains(&y) {
            return super::super::live_route_probe::press(h, key, false, cx).await;
        }
        scroll(h, (365. - y).clamp(-680., 680.), cx).await?;
    }
    anyhow::bail!("not reachable: {key}")
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    audio::bridge(rt).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    if let Err(e) = find(h, "od-song-5", cx).await {
        snapshot(h, out, "online-missing-rail", cx)?;
        return Err(e);
    }
    find(h, "od-list-5", cx).await?;
    snapshot(h, out, "online-top", cx)?;
    let b = find(h, "od-picker", cx).await?;
    scroll(h, 45. - b[1], cx).await?;
    snapshot(h, out, "online-shelves", cx)?;
    click(h, "od-refresh", cx).await?;
    frame(h, cx).await?;
    snapshot(h, out, "online-refresh", cx)?;
    click(h, "od-song-5", cx).await?;
    let mut info = None;
    for _ in 0..30 {
        frame(h, cx).await?;
        let snap = rt.app().playback().snapshot();
        if let Some(w) = snap.window
            && w.queue.total == 12
            && w.queue.index == 5
        {
            info = Some(w);
            break;
        }
    }
    let w = info.ok_or_else(|| {
        anyhow::anyhow!("click sixth song did not install the twelve-record queue")
    })?;
    let cur = w.current.unwrap().track_id;
    let queue = w.queue.id.clone();
    click(h, "od-song-5", cx).await?;
    frame(h, cx).await?;
    let state = rt.app().playback().snapshot();
    anyhow::ensure!(
        state.clock.state == twilight_core::PlaybackTransportState::Paused
            && state.window.as_ref().is_some_and(|r| r.queue.id == queue)
    );
    click(h, "od-list-0", cx).await?;
    let mut list = None;
    for _ in 0..35 {
        frame(h, cx).await?;
        let s = rt.app().playback().snapshot();
        if let Some(w) = s.window
            && w.queue.total == 211
        {
            list = Some(w);
            break;
        }
    }
    let list = list.ok_or_else(|| anyhow::anyhow!("playlist did not play its 211 entries"))?;
    rt.app().playback().pause()?;
    let read_queue = |qid: &str, total: usize, index: usize| -> anyhow::Result<Value> {
        let mut ids = Vec::new();
        for at in (0..total).step_by(100) {
            ids.extend(
                twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), qid, at, 100)?
                    .items
                    .into_iter()
                    .map(|r| r.track_id),
            )
        }
        let selected = ids
            .get(index)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("queue index {index} out of range ({})", ids.len()))?;
        Ok(json!({"total": total, "index": index, "selected": selected, "ids": ids}))
    };
    let list_index = usize::try_from(list.queue.index)
        .map_err(|_| anyhow::anyhow!("invalid playlist queue index: {}", list.queue.index))?;
    fs::write(
        out.join("queue-readback.json"),
        serde_json::to_vec_pretty(&[
            read_queue(&queue, 12, 5)?,
            read_queue(&list.queue.id, list.queue.total, list_index)?,
        ])?,
    )?;
    fs::write(
        out.join("online-native.json"),
        serde_json::to_vec_pretty(
            &json!({"source":"meridian","recommendedQueue":12,"clickedIndex":5,"current":cur,"repeatClickPaused":true,"playlistQueue":list.queue.total,"playlistIndex":list.queue.index,"hidden":true,"output":"bridge-pcm"}),
        )?,
    )?;
    Ok(())
}
