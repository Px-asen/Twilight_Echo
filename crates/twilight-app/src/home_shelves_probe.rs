//! Real listening writes, real library queue adoption and real hidden-window clicks.
use super::*;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent};
use std::time::Duration;
use twilight_core::twilight_db::{
    library::get_track_by_id,
    queue::{self, QueueInsertItem},
};
pub(super) fn pause_a12(rt: &Arc<TwilightRuntime>) -> anyhow::Result<()> {
    let items = (1..=12)
        .map(|i| QueueInsertItem {
            track_id: format!("a{i}"),
            snapshot_json: None,
        })
        .collect::<Vec<_>>();
    rt.app().playback().load_tracks(
        &items,
        11,
        twilight_core::PlaybackOrderMode::ListLoop,
        "library",
        false,
    )?;
    Ok(())
}
fn rows(h: H, cx: &mut AsyncApp) -> anyhow::Result<Vec<String>> {
    h.update(cx, |v, _, cx| {
        v.local_pages
            .read(cx)
            .model
            .home_shelves
            .rank
            .iter()
            .filter_map(|r| r.track_id.clone())
            .collect()
    })
}
async fn reveal(h: H, id: &str, wanted: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let mut prior = None;
    for _ in 0..18 {
        frame(h, cx).await?;
        let ok = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let current = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|rows| rows.first())
                .map(|r| r[1] + r[3] * 0.5);
            if let Some(y) = current {
                if (prior == Some(y) && (60.0..590.0).contains(&y))
                    || (y - wanted).abs() < 2.
                    || (y >= 60. && y <= 600. && wanted == 0.)
                {
                    return Ok::<_, anyhow::Error>(true);
                }
            }
            prior = current;
            let target = if wanted == 0. { 300. } else { wanted };
            let dy = current
                .map(|y| (target - y).clamp(-490., 490.))
                .unwrap_or(-440.);
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: gpui::point(px(500.), px(374.)),
                    delta: ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if ok {
            return Ok(());
        }
    }
    anyhow::bail!("failed to reveal {id}")
}
async fn neutral(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(18.), px(70.)),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reveal(h, id, 0., cx).await?;
    super::super::lyrics_settings_probe::click(h, id, cx)?;
    frame(h, cx).await
}
fn queue_ids(rt: &TwilightRuntime) -> anyhow::Result<(String, Vec<String>, i64)> {
    let q = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("queue missing"))?
        .queue;
    let page = queue::read_queue_page(rt.app().db(), &q.id, 0, 100)?;
    Ok((
        q.id,
        page.items.into_iter().map(|x| x.track_id).collect(),
        q.index as i64,
    ))
}
async fn wait_route(h: H, route: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..25 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.shell.read(cx).model.active_page_id == route
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("route did not reach {route}")
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    anyhow::ensure!(rows(h, cx)? == ["a1", "a2", "a3", "a4", "a5", "a6"]);
    reveal(h, "home-footprint-recent", 110., cx).await?;
    neutral(h, cx).await?;
    snapshot(h, out, "04-fallback", cx)?;
    for (id, seconds, plays, day) in [
        ("a12", 5400., 3, "2026-11-25"),
        ("a3", 4800., 2, "2026-11-23"),
        ("a2", 1800., 9, "2026-10-18"),
        ("a1", 360., 4, "2026-11-25"),
    ] {
        let t = get_track_by_id(rt.app().db(), id)?.unwrap();
        let stamp = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")?
            .and_hms_opt(4, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        rt.app().stats().record_playback_event(
            &twilight_core::ListeningEventInput {
                stat_key: format!("record:{id}"),
                title: t.title,
                artist: t.artist,
                cover: None,
                cover_source: None,
                day_key: Some(day.into()),
                delta_seconds: seconds,
                delta_plays: plays,
                delta_skips: 0,
                delta_completions: 0,
                played_at_ms: Some(stamp),
            },
            "local",
            id,
            None,
        )?;
    }
    let read = crate::library_projection::home_shelves::read(rt)?;
    fs::write(
        out.join("04-db-read.json"),
        serde_json::to_vec_pretty(&read)?,
    )?;
    for _ in 0..45 {
        if rows(h, cx)? == ["a12", "a3", "a2", "a1"] {
            break;
        }
        frame(h, cx).await?
    }
    anyhow::ensure!(
        rows(h, cx)? == ["a12", "a3", "a2", "a1"],
        "rank not refreshed {:?}",
        rows(h, cx)?
    );
    reveal(h, "home-footprint-recent", 110., cx).await?;
    neutral(h, cx).await?;
    snapshot(h, out, "04-ranked", cx)?;
    press(h, "home-month-prev", cx).await?;
    neutral(h, cx).await?;
    let october = snapshot(h, out, "04-october", cx)?;
    anyhow::ensure!(october["controls"]["home-calendar-2026-10"].is_array());
    press(h, "home-month-next", cx).await?;
    reveal(h, "home-gallery-all", 284., cx).await?;
    neutral(h, cx).await?;
    let lower = snapshot(h, out, "04-albums", cx)?;
    let checked = lower["locator"]["rows"].as_array().map_or(0, Vec::len);
    anyhow::ensure!(
        checked >= 2,
        "both measured rows of a12 must remain addressable: {}",
        lower["locator"]
    );
    // The active track appears on both the recent shelf and the ranking. The locator uses measured rows.
    if lower["locator"]["locate"].is_array() {
        super::super::lyrics_settings_probe::click(h, "home-locate-current", cx)?;
        for _ in 0..10 {
            frame(h, cx).await?;
            if h.update(cx, |v, _, cx| {
                v.local_pages.read(cx).home_scroll_observation()["locate"].is_null()
            })? {
                break;
            }
        }

        let back = snapshot(h, out, "04-located", cx)?;
        anyhow::ensure!(
            back["locator"]["locate"].is_null(),
            "locator failed to reveal a measured copy: {}",
            back["locator"]
        );
    }
    let before = queue_ids(rt)?.0;
    press(h, "home-rank-1", cx).await?;
    for _ in 0..20 {
        if queue_ids(rt)?.0 != before {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
    }
    let (first, rank_ids, idx) = queue_ids(rt)?;
    anyhow::ensure!(
        rank_ids.len() == 12 && rank_ids[idx as usize] == "a3",
        "incorrect namesake queue {rank_ids:?} {idx}"
    );
    press(h, "home-gallery-0", cx).await?;
    for _ in 0..25 {
        if queue_ids(rt)?.0 != first {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
    }
    anyhow::ensure!(
        rt.app().playback().snapshot().play_mode == twilight_core::PlaybackOrderMode::ListLoop
    );
    let (_, album, j) = queue_ids(rt)?;
    anyhow::ensure!(
        album == ["a1", "a2", "a5", "a8", "a11"] && j == 0,
        "album order {album:?}/{j}"
    );
    fs::write(
        out.join("04-queues.json"),
        serde_json::to_vec_pretty(
            &json!([{"selected":"a3","index":idx,"ids":rank_ids},{"index":j,"ids":album}]),
        )?,
    )?;
    press(h, "home-gallery-all", cx).await?;
    wait_route(h, "albums", cx).await?;
    key(h, "escape", cx)?;
    wait_route(h, "local-home", cx).await?;
    press(h, "home-footprint-recent", cx).await?;
    wait_route(h, "recent", cx).await?;
    key(h, "escape", cx)?;
    wait_route(h, "local-home", cx).await?;
    Ok(())
}
