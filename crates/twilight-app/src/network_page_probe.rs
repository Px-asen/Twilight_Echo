use super::*;
use NetworkSourcesAction as A;

async fn settle(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..80 {
        draw(h, c)?;
        let m = h.update(c, |a, _, _| {
            a.shared.lock().unwrap().network_sources.clone()
        })?;
        if !m.loading {
            anyhow::ensure!(m.error.is_none(), "network operation: {:?}", m.error);
            return Ok(());
        }
        c.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    anyhow::bail!("network operation timed out")
}
async fn ready(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    settle(h, c).await?;
    draw(h, c)?;
    Ok(())
}
fn reset_scroll(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(400.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(10000.))),
            ..Default::default()
        }),cx);
        w.refresh();
    })?;
    Ok(())
}
async fn press(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..12 {
        draw(h, c)?;
        let outside = c.update_window(h.into(), |_, w, cx| {
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let b = a.elements.get(id).and_then(|v| v.first()).ok_or_else(|| {
                anyhow::anyhow!(
                    "missing {id}: {:?}",
                    a.elements
                        .keys()
                        .filter(|k| k.starts_with("net-"))
                        .collect::<Vec<_>>()
                )
            })?;
            let y = b[1] + b[3] / 2.;
            if y < 45. || y > w.viewport_size().height.as_f32() - 110. {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(500.), px(400.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            px(if y < 45. { 350. } else { -350. }),
                        )),
                        ..Default::default()
                    }),
                    cx,
                );
                return Ok(true);
            }
            Ok::<_, anyhow::Error>(false)
        })??;
        if !outside {
            click(h, id, c)?;
            return ready(h, c).await;
        }
        c.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
    anyhow::bail!("could not reveal {id}")
}
async fn capture(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    reset_scroll(h, c)?;
    c.update_window(h.into(),|_,w,cx|w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:point(px(400.),px(18.)),..Default::default()}),cx))?;
    let _ = samples(h, c).await?;
    shot(h, c, out, name)
}
fn act(h: H, a: A, c: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(c, |app, _, cx| app.handle_network_action(a, cx))?;
    Ok(())
}
pub(super) async fn run(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    let port = std::env::var("TWILIGHT_GPUI_NAS_PORT")?;
    for name in ["海边音乐库", "工作室备用源"] {
        act(h, A::ToggleCreateForm, c)?;
        act(h, A::SelectAuthKind(NetworkAuthKind::Password), c)?;
        for (field, value) in [
            ("name", name),
            ("host", "127.0.0.1"),
            ("port", port.as_str()),
            ("username", "nas-fixture"),
            ("password", "only-for-local-nas"),
        ] {
            act(
                h,
                A::UpdateFormField {
                    field,
                    value: value.into(),
                },
                c,
            )?;
        }
        act(h, A::SaveProfile, c)?;
        ready(h, c).await?;
    }
    h.update(c, |a, _, _| {
        a.shared.lock().unwrap().network_sources.notice = None
    })?;
    capture(h, c, out, "profiles").await?;
    c.update_window(h.into(), |_, w, cx| {
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["net-profile-0"][0];
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.)),
                ..Default::default()
            }),
            cx,
        );
    })?;
    let begin = std::time::Instant::now();
    let mut hover = vec![];
    loop {
        draw(h, c)?;
        let value = c
            .update(|cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .values
                    .get("net-profile-0")
                    .cloned()
            })
            .ok_or_else(|| anyhow::anyhow!("missing profile motion"))?;
        hover.push(serde_json::from_str::<Value>(&value)?);
        if begin.elapsed().as_millis() > 240 {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    anyhow::ensure!(
        hover
            .iter()
            .any(|v| v["y"].as_f64().is_some_and(|y| y < 0. && y > -2.)),
        "card hover did not animate"
    );
    shot(h, c, out, "profile-hover")?;
    press(h, "net-browse-0", c).await?;
    capture(h, c, out, "root").await?;
    let entry = h
        .update(c, |app, _, _| {
            app.shared
                .lock()
                .unwrap()
                .network_sources
                .entries
                .iter()
                .enumerate()
                .find(|(_, e)| e.name == "Archive")
                .map(|(i, e)| format!("net-entry-open-{i}-{}", e.id))
        })?
        .ok_or_else(|| anyhow::anyhow!("Archive folder not returned"))?;
    press(h, &entry, c).await?;
    let directory = h.update(c, |a, _, _| {
        a.shared.lock().unwrap().network_sources.clone()
    })?;
    anyhow::ensure!(directory.current_path == "/Archive" && directory.entries.len() == 4);
    capture(h, c, out, "directory").await?;
    press(h, "net-bm-toggle", c).await?;
    anyhow::ensure!(h.update(c, |app, _, _| {
        app.shared
            .lock()
            .unwrap()
            .network_sources
            .profiles
            .iter()
            .any(|p| p.bookmarks.contains(&"/Archive".into()))
    })?);
    capture(h, c, out, "bookmarked").await?;
    press(h, "net-imp-dir", c).await?;
    capture(h, c, out, "imported").await?;
    let r = rt.clone();
    let indexed =
        gpui_tokio::Tokio::spawn(c, async move { r.network_sources().indexed_audio().await })
            .await??;
    anyhow::ensure!(indexed.len() == 4, "imported {} entries", indexed.len());
    press(h, "net-leave-browse", c).await?;
    press(h, "net-view-lib", c).await?;
    anyhow::ensure!(
        h.update(c, |a, _, _| a
            .shared
            .lock()
            .unwrap()
            .network_sources
            .library_entries
            .len())?
            == 4
    );
    capture(h, c, out, "library").await?;
    text(h, "net-lib-search-in", "Track_002", c)?;
    ready(h, c).await?;
    anyhow::ensure!(
        h.update(c, |a, _, _| a
            .shared
            .lock()
            .unwrap()
            .network_sources
            .library_entries
            .len())?
            == 1
    );
    capture(h, c, out, "searched").await?;
    text(h, "net-lib-search-in", "", c)?;
    ready(h, c).await?;
    crate::app_controller::navigation_motion_probe::resize(h, 700., 850., c).await?;
    capture(h, c, out, "library-narrow").await?;
    fs::write(
        out.join("page-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"loopbackOnly":true,"profiles":2,"directoryRows":4,"imported":indexed.len(),"filtered":1,"hover":hover,"viewport":[700,850]}),
        )?,
    )?;
    Ok(())
}
