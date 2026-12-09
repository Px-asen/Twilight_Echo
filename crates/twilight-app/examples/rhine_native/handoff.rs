use super::*;
use std::time::{Duration, Instant};

fn state(
    h: WindowHandle<RhineView>,
    cx: &mut AsyncApp,
) -> Result<(ReadingMode, String, usize, bool, f32)> {
    Ok(h.update(cx, |v, _, _| {
        (
            v.mode,
            v.selected_album()
                .map_or_else(String::new, |a| a.id.clone()),
            v.scene.returning_discs(),
            v.scene.handoff_settled(),
            v.scene.highest_returning_lift(),
        )
    })?)
}
async fn until(
    h: WindowHandle<RhineView>,
    cx: &mut AsyncApp,
    mut condition: impl FnMut(&(ReadingMode, String, usize, bool, f32)) -> bool,
) -> Result<()> {
    let start = Instant::now();
    loop {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        let s = state(h, cx)?;
        if condition(&s) {
            return Ok(());
        }
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(18),
            "native handoff timeout; state={s:?}"
        );
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}
fn key(h: WindowHandle<RhineView>, cx: &mut AsyncApp, key: &'static str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) async fn run(h: WindowHandle<RhineView>, cx: &mut AsyncApp, out: &Path) -> Result<()> {
    click(h, cx, "rhine-overview-toggle")?;
    frame(h, cx).await?;
    snap(h, cx, out, "overview-day")?;
    h.update(cx, |v, _, cx| {
        v.preferences.theme = twilight_gpu_fx::rhine::ArchiveTone::Night;
        v.save_preferences(cx);
    })?;
    frame(h, cx).await?;
    snap(h, cx, out, "overview-night")?;
    h.update(cx, |v, _, cx| {
        v.preferences.theme = twilight_gpu_fx::rhine::ArchiveTone::Day;
        v.scene.overview = false;
        v.save_preferences(cx);
    })?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    frame(h, cx).await?;
    let first = state(h, cx)?.1;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        v.save_preferences(cx)
    })?;
    frame(h, cx).await?;
    click(h, cx, "rhine-detail-next")?;
    until(h, cx, |s| s.1 != first && s.2 > 0 && s.4 <= 2.45).await?;
    let outgoing = state(h, cx)?;
    snap_sample(h, cx, out, "outgoing", false)?;
    key(h, cx, "up")?;
    until(h, cx, |s| s.1 == first && s.0 == ReadingMode::Album).await?;
    snap(h, cx, out, "reclaimed")?;
    until(h, cx, |s| s.1 == first && s.2 == 0 && s.3).await?;
    // Two inputs during one text exit choose the last destination. Input before
    // the exit completes should not briefly present the intermediate album.
    // The original reference issues this pair only after the previous menu has
    // returned. Await its finite 360ms reveal with actual native window draws.
    for _ in 0..4 {
        frame(h, cx).await?;
    }
    let double_target = h.update(cx, |v, _, _| {
        v.scene
            .album_at(twilight_gpu_fx::rhine::ArchiveCell {
                lane: v.scene.selected.lane,
                row: v.scene.selected.row + 2,
            })
            .unwrap()
            .to_owned()
    })?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        for _ in 0..2 {
            w.dispatch_keystroke(Keystroke::parse("down").unwrap(), cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    let mut visited = Vec::new();
    until(h, cx, |s| {
        if visited.last() != Some(&s.1) {
            visited.push(s.1.clone());
        }
        s.1 == double_target && s.2 > 0
    })
    .await
    .with_context(|| format!("double request: expected {double_target}, visited {visited:?}"))?;
    anyhow::ensure!(
        visited
            .iter()
            .all(|id| id == &first || id == &double_target),
        "an intermediate queued album was committed: {visited:?}"
    );
    snap(h, cx, out, "latest-target")?;
    key(h, cx, "escape")?;
    until(h, cx, |s| s.0 == ReadingMode::Shelf && s.2 == 0 && s.3).await?;
    snap(h, cx, out, "cancelled-shelf")?;
    std::fs::write(
        out.join("handoff-receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"first":first,"outgoingId":outgoing.1,"returningOnSwitch":outgoing.2,"measuredReturningLift":outgoing.4,"reselected":first,"visitedDuringDouble":visited,"latestTarget":double_target,"cancelled":format!("{:?}",state(h,cx)?)}),
        )?,
    )?;
    Ok(())
}
