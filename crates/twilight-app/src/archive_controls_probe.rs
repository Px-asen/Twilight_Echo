//! Additional Aurora input checks, after the regular theme switch and restart shots.
use super::*;
fn page(h: H, cx: &mut AsyncApp) -> anyhow::Result<Vec<String>> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| a.elements.clear());
        w.refresh();
        w.simulate_next_frame(cx);
        let _ = w.draw(cx);
        let mut rows = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .iter()
            .filter_map(|(id, pos)| {
                Some((pos.first()?[0], id.strip_prefix("arc-record-")?.to_string()))
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(rows.into_iter().map(|(_, v)| v).collect())
    })?
}
pub(super) async fn run(h: H, dir: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let first = page(h, cx)?;
    anyhow::ensure!(
        first == ["a12", "a11", "a10", "a9"],
        "expected four newest recordings with the sidebar open, got {first:?}"
    );
    let click = super::super::live_route_probe::press;
    click(h, "arc-page-next", false, cx).await?;
    frame(h, cx).await?;
    let next = page(h, cx)?;
    anyhow::ensure!(next == ["a8", "a7", "a6", "a5"], "second shelf: {next:?}");
    snap(h, dir, "archive-next", cx)?;
    click(h, "arc-tab-recent", false, cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(page(h, cx)?.is_empty());
    snap(h, dir, "archive-recent-empty", cx)?;
    super::super::lyrics_settings_probe::key(h, "end", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        page(h, cx)? == first,
        "End must select added and reset the page"
    );
    // Scroll the real home, without invoking a navigation target or changing the paused queue.
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(850.), px(500.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1500.))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    let lower = snap(h, dir, "archive-discover", cx)?;
    anyhow::ensure!(
        lower["controls"]["arc-resume-btn"].is_array()
            && lower["controls"]["arc-all-albums"].is_array()
    );
    click(h, "arc-browse-all", false, cx).await?;
    frame(h, cx).await?;
    let visited = h.update(cx, |v, _, cx| v.shell.read(cx).model.active_page_id.clone())?;
    anyhow::ensure!(visited == "allSongs", "Browse all reached {visited}");
    super::super::live_route_probe::sidebar(h, "local-home", cx).await?;
    fs::write(
        dir.join("archive-actions.json"),
        serde_json::to_vec_pretty(
            &json!({"added":first,"next":next,"recent":[],"current":lower["current"],"browseAll":visited}),
        )?,
    )?;
    Ok(())
}
