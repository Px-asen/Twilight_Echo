//! Real GPUI sidebar -> filtered catalog -> home card, on the isolated native Bridge.
use super::*;
fn state(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let p = rt.app().playback().snapshot();
    let w = p.window.ok_or_else(|| anyhow::anyhow!("no queue"))?;
    let rows = queue::read_queue_page(rt.app().db(), &w.queue.id, 0, 100)?.items;
    Ok(
        json!({"qid":w.queue.id,"current":w.current.as_ref().map(|i|i.track_id.clone()),"ids":rows.iter().map(|r|r.track_id.clone()).collect::<Vec<_>>(),"clock":p.clock,"mode":p.play_mode}),
    )
}
fn safe(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let n = rt.app().playback().native().unwrap();
    anyhow::ensure!(
        n.engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
            && n.router.committed_config().output.as_str() == "bridge-pcm"
    );
    Ok(())
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let press = super::super::live_route_probe::press;
    let key = super::super::lyrics_settings_probe::key;
    let route = super::super::live_route_probe::sidebar;
    safe(rt)?;
    route(h, "allSongs", cx).await?;
    press(h, "sl-album-filter", false, cx).await?;
    press(h, "album-filter-rate", false, cx).await?;
    for digit in ["4", "4", "1", "0", "0"] {
        key(h, digit, cx)?;
    }
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    press(h, "sl-album-filter", false, cx).await?;
    let filtered = h.update(cx, |v, _, _| {
        v.library_view
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .rows(0..12)
            .unwrap()
            .into_iter()
            .map(|(_, t)| t.id)
            .collect::<Vec<_>>()
    })?;
    anyhow::ensure!(
        filtered == ["a2", "a4", "a6", "a8", "a10", "a12"],
        "wrong filter {filtered:?}"
    );
    super::super::catalog_table_probe::pointer(h, 0, cx)?;
    frame(h, cx).await?;
    safe(rt)?;
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    let prior = state(rt)?;
    anyhow::ensure!(
        prior["ids"] == json!(filtered) && prior["current"] == "a2",
        "table queue did not follow its filter: {prior}"
    );
    rt.app().playback().pause()?;
    frame(h, cx).await?;
    route(h, "local-home", cx).await?;
    for _ in 0..5 {
        if cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("arc-record-a3")
        }) {
            break;
        }
        press(h, "arc-page-next", false, cx).await?;
    }
    snap(h, out, "home-queue-before", cx)?;
    safe(rt)?;
    press(h, "arc-record-a3", false, cx).await?;
    let after = state(rt)?;
    snap(h, out, "home-queue-after", cx)?;
    let expected = (1..=12).map(|i| format!("a{i}")).collect::<Vec<_>>();
    let pass = after["ids"] == json!(expected) && after["current"] == "a3";
    let mut report = json!({"source":"44.1 kHz filtered catalog, a2 paused; choose same-title a3 from the added shelf","before":prior,"after":after,"want":expected,"pass":pass});
    if pass {
        press(h, "arc-record-a3", false, cx).await?;
        let toggle = state(rt)?;
        report["sameCurrent"] = toggle.clone();
        anyhow::ensure!(
            toggle["qid"] == after["qid"]
                && toggle["current"] == "a3"
                && toggle["clock"]["state"] == "paused"
        );
    }
    rt.app().playback().pause()?;
    fs::write(
        out.join("home-queue-actions.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    anyhow::ensure!(
        pass,
        "home selection did not replace the filtered queue with insertion-order library"
    );
    Ok(())
}
