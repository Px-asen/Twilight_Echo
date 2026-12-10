//! Real window input for ordinary saved-playlist controls, before membership writes.
use super::*;

pub(super) async fn text(h: H, id: &str, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, id, false, cx).await?;
    key(h, "ctrl-a", cx)?;
    key(h, "backspace", cx)?;
    if !value.is_empty() {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let mut stroke = gpui::Keystroke::parse("a")?;
            stroke.key_char = Some(value.into());
            w.dispatch_keystroke(stroke, cx);
            Ok::<_, anyhow::Error>(())
        })??;
    }
    key(h, "enter", cx)?;
    ready(h, cx).await
}
async fn count(h: H, total: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    ready(h, cx).await?;
    let n = h.update(cx, |v, _, cx| {
        v.local_pages
            .read(cx)
            .library_rows
            .as_ref()
            .map_or(0, |s| s.total)
    })?;
    anyhow::ensure!(n == total, "filter count {n}, expected {total}");
    Ok(())
}
pub(super) async fn context(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("sl-row-0")
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing row context"))?;
        let position = gpui::point(px(b[0] + 8.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, cx).await
}
async fn drag(h: H, from: usize, to: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let point = cx.update(|cx| {
        let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        [from, to].map(|i| {
            let b = a[&format!("sl-row-{i}")][0];
            gpui::point(px(b[0] + 8.), px(b[1] + b[3] / 2.))
        })
    });
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position: point[0],
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    for position in [point[0] + gpui::point(px(0.), px(9.)), point[1]] {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position,
                    pressed_button: Some(gpui::MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position: point[1],
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, cx).await
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    press(h, "sl-album-filter", false, cx).await?;
    frame(h, cx).await?;
    press(h, "album-filter-sort-trigger", false, cx).await?;
    frame(h, cx).await?;
    press(h, "album-filter-sort-opt-2", false, cx).await?;
    ready(h, cx).await?;
    press(h, "album-filter-direction-trigger", false, cx).await?;
    frame(h, cx).await?;
    press(h, "album-filter-direction-opt-1", false, cx).await?;
    ready(h, cx).await?;
    press(h, "album-filter-lossless", false, cx).await?;
    count(h, 408, cx).await?;
    press(h, "album-filter-dsd", false, cx).await?;
    count(h, 0, cx).await?;
    press(h, "album-filter-dsd", false, cx).await?;
    count(h, 408, cx).await?;
    for (id, value, n) in [
        ("album-filter-rate", "44100", 0),
        ("album-filter-rate", "48000", 408),
        ("album-filter-depth", "16", 0),
        ("album-filter-depth", "24", 408),
        ("album-filter-folder", "C:/Absent", 0),
        ("album-filter-folder", "", 408),
        ("album-filter-provider", "absent", 0),
        ("album-filter-provider", "mock", 408),
    ] {
        text(h, id, value, cx).await?;
        count(h, n, cx).await?;
    }
    let saved = db::album_view::AlbumViewState::read_playlist(rt.app().db(), "Manual selection")?;
    anyhow::ensure!(
        saved.filters.count() == 4
            && saved.sort_key == db::album_view::AlbumSort::Artist
            && saved.sort_direction == db::library::SortDirection::Desc
    );
    shot(h, out, "manual-filter-panel", cx)?;
    press(h, "sl-album-filter", false, cx).await?;
    h.update(cx, |v, _, cx| {
        v.navigate_to_page("playlists", cx);
        v.open_saved_playlist("source".into(), true, cx);
    })?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .local_pages
            .read(cx)
            .model
            .manual_view
            .clone())?
            == saved
    );
    let reopened = db::TwilightDb::open(rt.app().db().path().unwrap())?;
    anyhow::ensure!(
        db::album_view::AlbumViewState::read_playlist(&reopened, "Manual selection")? == saved
    );
    press(h, "sl-album-filter", false, cx).await?;
    frame(h, cx).await?;
    shot(h, out, "manual-filter-reopened", cx)?;
    press(h, "album-filter-reset", false, cx).await?;
    count(h, 408, cx).await?;
    press(h, "sl-album-filter", false, cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .local_pages
            .read(cx)
            .model
            .manual_view
            .clone())?
            == db::album_view::AlbumViewState::playlist_default()
    );
    press(h, "manual-export-format", false, cx).await?;
    frame(h, cx).await?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    press(h, "manual-export-pls", false, cx).await?;
    frame(h, cx).await?;
    shot(h, out, "manual-export-format", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .local_pages
            .read(cx)
            .model
            .maintenance
            .effective_playlist_export_format()
            .to_owned())?
            == "pls"
    );
    press(h, "manual-export-format", false, cx).await?;
    frame(h, cx).await?;
    press(h, "manual-export-m3u8", false, cx).await?;
    frame(h, cx).await?;
    drag(h, 0, 2, cx).await?;
    let rows = personal::get_playlist_items(rt.app().db(), "source")?;
    anyhow::ensure!(
        rows[..4]
            .iter()
            .map(|r| r.track_id.as_str())
            .eq(["mock:1", "mock:2", "mock:0", "mock:3"])
    );
    shot(h, out, "manual-dragged", cx)?;
    drag(h, 2, 0, cx).await?;
    anyhow::ensure!(
        personal::get_playlist_items(rt.app().db(), "source")?
            .iter()
            .enumerate()
            .all(|(i, r)| r.track_id == format!("mock:{i}"))
    );
    shot(h, out, "manual-controls-restored", cx)?;
    Ok(())
}
