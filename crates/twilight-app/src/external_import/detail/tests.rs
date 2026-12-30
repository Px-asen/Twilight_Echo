use super::*;
use gpui::{
    AsyncApp, Bounds, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, WindowBounds,
    WindowOptions, point, size,
};
use twilight_core::twilight_db::playlist_membership;
use twilight_ui::audit::NativeUiAudit;

#[test]
#[ignore = "requires a Windows graphics session; run alone"]
fn imported_batch_window() {
    let dir = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        dir.path(),
        None,
    ))
    .unwrap();
    let db = rt.app().db();
    db.write(|tx|{
        tx.execute("INSERT INTO playlists(id,name,kind,created_at,updated_at,metadata_json) VALUES('test','夏夜散步','imported',1,1,?1)",[json!({"imported":{"generation":"seed","membershipRevision":0,"source":{"label":"试听歌单"}}}).to_string()])?;
        Ok(())
    }).unwrap();
    let tracks=(0..232).map(|i|json!({"id":format!("test:{i}"),"title":format!("晚风 {i:03}"),"artist":"海边乐队","album":"日落以后","source":"test","duration":210,"filePath":"","fileName":"sea.flac"})).collect::<Vec<_>>();
    playlist_membership::append_snapshots(db, "test", &tracks).unwrap();
    let status = Arc::new(std::sync::Mutex::new(None));
    let result = status.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(NativeUiAudit::default());
        let mut theme = ActiveThemeState::default();
        theme.set_mode(twilight_theme::ThemeMode::Light, false);
        cx.set_global(theme);
        let h = cx
            .open_window_sync(
                WindowOptions {
                    kind: gpui::WindowKind::PopUp,
                    display_id: Some(cx.primary_display().unwrap().id()),
                    window_background: gpui::WindowBackgroundAppearance::Transparent,
                    titlebar: None,
                    is_movable: false,
                    is_resizable: false,
                    show: false,
                    focus: false,
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1060.), px(800.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut s = Detail::new(Some(ExternalImports::new(&rt)), Arc::new(|_| {}));
                        s.enter("test".into(), cx);
                        s
                    })
                },
            )
            .unwrap();
        cx.spawn(async move |cx| {
            let check = exercise(h, cx).await;
            drop(rt);
            *result.lock().unwrap() = Some(check);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    status.lock().unwrap().take().unwrap().unwrap();
}

async fn exercise(h: gpui::WindowHandle<Detail>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let frame = |name: &str, cx: &mut AsyncApp| {
        cx.update(|cx| {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                if !name.is_empty()
                    && let Some(dir) = std::env::var_os("TWILIGHT_PLAYLIST_SHOTS")
                {
                    w.render_to_image()
                        .unwrap()
                        .save(std::path::Path::new(&dir).join(format!("{name}.png")))
                        .unwrap();
                }
            })
        })
    };
    let click = |key: &str, cx: &mut AsyncApp| -> anyhow::Result<()> {
        let bounds = cx.update(|cx| {
            cx.global::<NativeUiAudit>()
                .elements
                .get(key)
                .and_then(|v| v.first())
                .copied()
        });
        let [x, y, width, height] = bounds.ok_or_else(|| anyhow::anyhow!("missing {key}"))?;
        let position = point(px(x + width / 2.), px(y + height / 2.));
        let button = MouseButton::Left;
        cx.update(|cx| {
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
        })?;
        frame("", cx)
    };
    ready(h, cx).await?;
    frame("browse", cx)?;
    click("import-batch-start", cx)?;
    anyhow::ensure!(h.update(cx, |s, _, _| s.batch.active)?, "start");
    click("import-play-row-0", cx)?;
    anyhow::ensure!(
        h.update(cx, |s, _, _| s.batch.picked.len() == 1 && !s.pending)?,
        "row"
    );
    click("import-batch-invert", cx)?;
    anyhow::ensure!(
        h.update(cx, |s, _, _| s.batch.picked.len() == 231)?,
        "invert"
    );
    click("import-batch-all", cx)?;
    frame("batch", cx)?;
    anyhow::ensure!(h.update(cx, |s, _, _| s.batch.picked.len() == 232)?, "all");
    h.update(cx, |s, _, cx| {
        s.query = "晚风".into();
        s.sort = "title".into();
        s.reset_page(200);
        s.load(false, cx);
    })?;
    ready(h, cx).await?;
    frame("", cx)?;
    h.update(cx, |s, _, _| {
        s.browsing.scroll.set_offset(point(px(0.), px(-450.)))
    })?;
    frame("", cx)?;
    let before = h.update(cx, |s, _, cx| {
        let before = s.browsing.scroll.offset();
        s.leave(cx);
        s.enter("test".into(), cx);
        before
    })?;
    ready(h, cx).await?;
    frame("returned", cx)?;
    let after = h.update(cx, |s, _, _| {
        (
            s.query.clone(),
            s.sort.clone(),
            s.offset,
            s.browsing.scroll.offset(),
            s.batch.active,
        )
    })?;
    anyhow::ensure!(
        before.y < px(-400.) && after == ("晚风".into(), "title".into(), 200, before, false),
        "restore: {before:?}, {after:?}"
    );
    Ok(())
}
async fn ready(h: gpui::WindowHandle<Detail>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..200 {
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
        let (done, error) = h.update(cx, |s, _, _| (s.request.is_none(), s.error.clone()))?;
        anyhow::ensure!(error.is_empty(), "{error}");
        if done {
            return Ok(());
        }
    }
    anyhow::bail!("import timed out")
}
