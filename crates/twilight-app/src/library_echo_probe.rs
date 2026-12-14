//! `default_home_states <dir> shelves-{light,dark,narrow,motion}`. All changes are in the
//! disposable profile used by the Echo song-list probe. `shelves-search-light` (also dark,
//! narrow, motion, wide) goes straight to search with the sidebar open at desktop size.
//! Use `wide` on a display that can fit a 1496 × 855 logical viewport.
use super::*;
use gpui::EntityInputHandler;

async fn enter_query(h: H, state: &Value, button: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let start = if button {
        "search-echo-submit"
    } else {
        "native-search-input"
    };
    let field = centre(state, start, 0).ok_or_else(|| anyhow::anyhow!("no visible {start}"))?;
    click_at(h, field, cx)?;
    frame(h, cx).await?;
    for part in ["Gl", "ass"] {
        cx.update_window(h.into(), |_, w, cx| {
            let editor = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .text_inputs
                .get("streaming-unified-search")
                .and_then(|input| input.upgrade())
                .ok_or_else(|| anyhow::anyhow!("missing search editor"))?;
            anyhow::ensure!(
                editor.read(cx).focus_handle().is_focused(w),
                "search lost focus before {part}"
            );
            editor.update(cx, |editor, cx| editor.replace_text_in_range(None, part, w, cx));
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    if button {
        super::super::super::live_route_probe::press(h, "search-echo-submit", false, cx).await
    } else {
        key(h, "enter", cx)
    }
}

async fn sample_motion(h: H, out: &Path, page: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    // Encoding a full PNG can take longer than the entire tab transition in a debug build.
    let mut frames_to_save = Vec::new();
    for i in 0..10 {
        cx.update_window(h.into(), |_, w, cx| w.simulate_next_frame(cx))?;
        let name = format!("{page}-{i}");
        let (state, pixels) = capture_frame(h, out, &name, cx)?;
        frames_to_save.push((name, pixels));
        if i == 5 {
            let id = if page == "search" {
                "native-search-kind-Albums"
            } else {
                "collection-card-0"
            };
            let at = centre(&state, id, 0).ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
            if page == "search" {
                click_at(h, at, cx)?;
            } else {
                pointer(h, at.0, at.1, cx)?;
            }
        }
        cx.background_executor()
            .timer(std::time::Duration::from_millis(36))
            .await;
    }
    if page == "search" {
        h.update(cx, |v, _, cx| {
            v.handle_streaming_action(StreamingAction::SubmitSearch("Glass".into()), cx)
        })?;
        for i in 0..6 {
            cx.update_window(h.into(), |_, w, cx| w.simulate_next_frame(cx))?;
            let name = format!("query-{i}");
            let (_, pixels) = capture_frame(h, out, &name, cx)?;
            frames_to_save.push((name, pixels));
            cx.background_executor()
                .timer(std::time::Duration::from_millis(26))
                .await;
        }
    } else {
        pointer(h, 6., 360., cx)?;
        frames(h, 2, cx).await?;
        shoot(h, out, &format!("{page}-rest"), cx)?;
    }
    for (name, pixels) in frames_to_save {
        pixels.save(out.join(format!("{name}.png")))?;
    }
    Ok(())
}

pub(super) async fn exercise(
    h: H,
    out: &Path,
    motion: bool,
    search_only: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let pages: &[&str] = if search_only {
        &["search"]
    } else {
        &["folders", "search"]
    };
    for (index, &page) in pages.iter().enumerate() {
        pointer(h, 6., 360., cx)?;
        if index > 0 {
            h.update(cx, |v, _, cx| v.navigate_to_page(page, cx))?;
        }
        if motion {
            sample_motion(h, out, page, cx).await?;
            continue;
        }
        frames(h, 7, cx).await?;
        let state = shoot(h, out, page, cx)?;
        if page == "search" {
            let button = search_only && state["viewport"][0].as_f64().unwrap_or_default() > 600.;
            enter_query(h, &state, button, cx).await?;
            frames(h, 9, cx).await?;
            let songs = shoot(h, out, "search-songs", cx)?;
            anyhow::ensure!(
                centre(&songs, "search-result-0-hit", 0).is_some(),
                "no visible song result"
            );
            let row = centre(&songs, "search-result-0-hit", 0).unwrap();
            click_at(h, row, cx)?;
            frame(h, cx).await?;
            let clicked = shoot(h, out, "search-clicked", cx)?;
            if clicked["controls"].get("search-selection-content").is_none() {
                key(h, "space", cx)?;
                frame(h, cx).await?;
            }
            let selected = shoot(h, out, "search-selected", cx)?;
            anyhow::ensure!(
                selected["controls"].get("search-selection-content").is_some(),
                "missing selection toolbar"
            );
            super::super::super::live_route_probe::press(h, "native-search-kind-Albums", false, cx).await?;
            frames(h, 7, cx).await?;
            let albums = shoot(h, out, "search-albums", cx)?;
            anyhow::ensure!(
                centre(&albums, "search-collection-0-hit", 0).is_some(),
                "no visible album result"
            );
            super::super::super::live_route_probe::press(h, "search-source-trigger", false, cx).await?;
            frames(h, 3, cx).await?;
            shoot(h, out, "search-sources", cx)?;
            key(h, "escape", cx)?;
            h.update(cx, |v, _, cx| {
                v.handle_streaming_action(StreamingAction::SubmitSearch("没有这首歌".into()), cx)
            })?;
            frames(h, 6, cx).await?;
            shoot(h, out, "search-empty", cx)?;
            if search_only {
                super::super::super::live_route_probe::press(h, "native-search-input", false, cx).await?;
                key(h, "ctrl-a", cx)?;
                key(h, "backspace", cx)?;
                frames(h, 3, cx).await?;
                let cleared = shoot(h, out, "search-cleared", cx)?;
                anyhow::ensure!(
                    cleared["controls"]["native-search-input"] == state["controls"]["native-search-input"],
                    "clearing the query did not restore the search box"
                );
            }
            continue;
        }
        let key = "collection-card-0";
        let at = centre(&state, key, 0).ok_or_else(|| anyhow::anyhow!("missing visible {key} on {page}"))?;
        hover_shot(h, out, &format!("{page}-hover"), at, cx).await?;
        click_at(h, at, cx)?;
        pointer(h, 6., 360., cx)?;
        frames(h, 8, cx).await?;
        let detail = shoot(h, out, &format!("{page}-detail"), cx)?;
        let action = "sl-folder-back";
        anyhow::ensure!(
            detail["controls"].get(action).is_some(),
            "{page} detail missing {action}"
        );
    }
    Ok(())
}
