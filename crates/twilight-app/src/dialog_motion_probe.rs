use super::*;
use gpui::WindowHandle;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use serde_json::Value;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
type Handle = WindowHandle<TwilightDesktopApp>;

pub(super) fn click(h: Handle, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = audit
            .elements
            .get(id)
            .and_then(|a| a.first())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "missing {id}; tools {:?}",
                    audit
                        .elements
                        .keys()
                        .filter(|k| k.contains("playlist") || k.contains("dlg"))
                        .collect::<Vec<_>>()
                )
            })?;
        let p = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
        anyhow::ensure!(w.is_visible() && unsafe { GetForegroundWindow() } != hwnd);
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn shoot(h: Handle, name: &str, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut frames = Vec::new();
    let mut reversed = false;
    loop {
        let (v, img) = cx.update_window(h.into(), |_, w, cx| {
            anyhow::ensure!(
                w.is_visible()
                    && unsafe { GetForegroundWindow() }
                        != crate::capture::extract_window_hwnd(w).unwrap()
            );
            w.refresh();
            w.draw(cx).clear(cx);
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut v = a
                .values
                .get("dialog-motion")
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .unwrap_or_default();
            v["ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
            v["focus"] = json!(format!("{:?}", w.focused(cx)));
            v["panel"] = json!(a.elements.get("dialog-motion-panel"));
            v["viewport"] = json!([
                w.viewport_size().width.as_f32(),
                w.viewport_size().height.as_f32()
            ]);
            v["scaleFactor"] = json!(w.scale_factor());
            Ok::<_, anyhow::Error>((v, w.render_to_image()?))
        })??;
        frames.push((v.clone(), img));
        if name == "reverse"
            && !reversed
            && v["open"] == true
            && v["moving"] == true
            && v["pose"][0].as_f64().is_some_and(|a| a > 0.01 && a < 0.95)
        {
            click(h, "dlg-cancel", cx)?;
            reversed = true;
        }
        if start.elapsed() > Duration::from_millis(520) && frames.len() > 3 {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(7))
            .await;
    }
    let mut states = Vec::new();
    for (i, (mut s, img)) in frames.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        s["file"] = json!(file);
        img.save(out.join(file))?;
        states.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&states)?,
    )?;
    Ok(states)
}
pub(super) async fn run(
    h: Handle,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(cx, |v, w, cx| {
        v.sync_shell_chrome(cx);
        crate::capture::present_motion_fixture(w, 1264., 727.)
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    // Same navigation disclosure as the source fixture; compare the real page behind the scrim.
    if !h.update(cx,|v,_,cx|v.shell.read(cx).model.menu_open)? {
        click(h,"tb-menu",cx)?;
        cx.background_executor().timer(Duration::from_millis(400)).await;
    }
    if !h.update(cx,|v,_,cx|v.shell.read(cx).model.expanded_groups.iter().any(|g|g=="local-library"))? {
        click(h,"nav-group-local-library",cx)?;
        cx.background_executor().timer(Duration::from_millis(180)).await;
    }
    click(h, "playlist-rename", cx)?;
    let ret = cx.update_window(h.into(), |_, w, cx| format!("{:?}", w.focused(cx)))?;
    let enter = shoot(h, "enter", out, cx).await?;
    let mid = |s: &Value| s["pose"][0].as_f64().is_some_and(|a| a > 0.01 && a < 0.99);
    anyhow::ensure!(
        enter.iter().any(mid) && enter.last().unwrap()["pose"][0] == 1.,
        "missing entering frame"
    );
    click(h, "dlg-cancel", cx)?;
    let leave = shoot(h, "leave", out, cx).await?;
    anyhow::ensure!(
        leave
            .iter()
            .any(|s| mid(s) && s["retained"] == 2 && s["shield"] == true),
        "missing inert retained exit"
    );
    anyhow::ensure!(
        leave.last().unwrap()["id"] == Value::Null && leave.last().unwrap()["focus"] == ret,
        "focus did not return to {ret}: {:?}",
        leave.last()
    );
    click(h, "playlist-rename", cx)?;
    let reverse = shoot(h, "reverse", out, cx).await?;
    anyhow::ensure!(
        reverse
            .iter()
            .any(|f| f["open"] == true && f["moving"] == true)
            && reverse.iter().any(|f| f["shield"] == true)
            && reverse.last().unwrap()["id"].is_null(),
        "immediate cancel did not exit"
    );
    click(h,"sl-row-0-title",cx)?;
    let info=shoot(h,"track-info-open",out,cx).await?;
    anyhow::ensure!(info.iter().any(mid) && info.last().unwrap()["id"]=="track-info","track title did not open details");
    click(h,"ti-close",cx)?;
    let info=shoot(h,"track-info-close",out,cx).await?;
    anyhow::ensure!(info.iter().any(|s|mid(s)&&s["retained"]==2) && info.last().unwrap()["id"].is_null());
    for (name, mode) in [
        ("reduced", twilight_core::MotionPreference::Reduced),
        ("off", twilight_core::MotionPreference::Off),
    ] {
        rt.app().update_settings(|s| s.motion_preference = mode)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        click(h, "playlist-rename", cx)?;
        let open = shoot(h, &format!("{name}-open"), out, cx).await?;
        anyhow::ensure!(
            open.iter()
                .filter(|s| s["open"] == true)
                .all(|s| s["pose"][1] == 1.)
                && open.last().unwrap()["open"] == true
        );
        if name == "off" {
            anyhow::ensure!(open.iter().all(|s| s["moving"] != true));
        }
        click(h, "dlg-cancel", cx)?;
        let close = shoot(h, &format!("{name}-close"), out, cx).await?;
        anyhow::ensure!(close.last().unwrap()["id"].is_null());
    }
    Ok(())
}
