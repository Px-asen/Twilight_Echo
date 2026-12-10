//! Observe the native home scroller and click its real overlay buttons; never send system input.
use super::*;
fn see(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |v, w, cx| {
        hidden(w)?;
        let rt = v.runtime.as_ref().unwrap();
        let p = rt.app().playback().snapshot();
        let q = p.window.unwrap();
        let mut j = v.local_pages.read(cx).home_scroll_observation();
        j["current"] = json!(q.current.map(|r| r.track_id));
        j["queue"] = json!(q.queue.id);
        j["count"] = json!(q.queue.total);
        Ok(j)
    })?
}
async fn down(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(850.), px(500.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1600.))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}

pub(super) async fn run(
    h: H,
    out: &Path,
    slug: &str,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let press = super::super::live_route_probe::press;
    let mut stages = serde_json::Map::new();
    let mut record = |key: &str, h: H, cx: &mut AsyncApp| -> anyhow::Result<Value> {
        let v = see(h, cx)?;
        stages.insert(key.into(), v.clone());
        snap(h, out, key, cx)?;
        fs::write(
            out.join("home-locator-actions.json"),
            serde_json::to_vec_pretty(&stages)?,
        )?;
        Ok(v)
    };
    press(h, "tb-menu", false, cx).await?;
    settle_pointer(h, cx).await?;
    let first = record("unlisted", h, cx)?;
    anyhow::ensure!(
        first["rows"] == json!([]) && first["locate"].is_null() && first["top"].is_null(),
        "{first}"
    );
    if slug == "aurora-reference" {
        down(h, cx).await?;
        let lower = record("only-top", h, cx)?;
        anyhow::ensure!(
            lower["locate"].is_null() && lower["top"].is_array(),
            "{lower}"
        );
        press(h, "home-scroll-top", false, cx).await?;
        frame(h, cx).await?;
        let back = record("back-at-top", h, cx)?;
        anyhow::ensure!(back["offset"].as_f64().unwrap() < 1.);
        for _ in 0..4 {
            if !see(h, cx)?["rows"].as_array().unwrap().is_empty() {
                break;
            }
            press(h, "arc-page-next", false, cx).await?;
        }
        let listed = record("current-shelf", h, cx)?;
        anyhow::ensure!(
            listed["rows"].as_array().unwrap().len() == 1 && !listed["locate"].is_array(),
            "{listed}"
        );
        rt.app().playback().jump_to_queue_index(10, None, false)?;
        frame(h, cx).await?;
        let changed = record("different-current", h, cx)?;
        anyhow::ensure!(
            changed["rows"] == json!([])
                && changed["locate"].is_null()
                && changed["queue"] == first["queue"]
                && changed["current"] == "a11",
            "{changed}"
        );
    } else {
        anyhow::ensure!(slug == "paper-light");
        // a8 is fifth on Sound Field's visible shelf. It is rendered but below this viewport.
        rt.app().playback().jump_to_queue_index(7, None, false)?;
        frame(h, cx).await?;
        let off = record("locate-offscreen", h, cx)?;
        anyhow::ensure!(
            off["rows"].as_array().unwrap().len() == 1
                && off["locate"].is_array()
                && off["top"].is_null(),
            "{off}"
        );
        press(h, "home-locate-current", false, cx).await?;
        frame(h, cx).await?;
        let on = record("located", h, cx)?;
        let target = off["target"].as_f64().unwrap();
        let actual = on["offset"].as_f64().unwrap();
        anyhow::ensure!(
            on["locate"].is_null()
                && (actual - target).abs() < 2.
                && on["queue"] == first["queue"]
                && on["current"] == "a8",
            "target={target}: {on}"
        );
        rt.app().playback().jump_to_queue_index(0, None, false)?;
        frame(h, cx).await?;
        let absent = record("other-track", h, cx)?;
        anyhow::ensure!(
            absent["rows"] == json!([])
                && absent["locate"].is_null()
                && absent["queue"] == first["queue"],
            "{absent}"
        );
    }
    let last = see(h, cx)?;
    super::super::live_route_probe::sidebar(h, "albums", cx).await?;
    anyhow::ensure!(cx.update(|cx| {
        let audit = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        !audit.contains_key("home-scroll-top") && !audit.contains_key("home-locate-current")
    }));
    super::super::live_route_probe::sidebar(h, "local-home", cx).await?;
    let returned = record("returned-from-albums", h, cx)?;
    anyhow::ensure!(
        returned["queue"] == last["queue"]
            && returned["current"] == last["current"]
            && returned["offset"].as_f64().unwrap() < 1.,
        "{returned}"
    );
    Ok(())
}
