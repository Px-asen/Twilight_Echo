use super::*;
use gpui::{
    AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    WindowHandle,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};
use twilight_ui::overlays::{GlobalNoticeRequest, ToastKind};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
type H = WindowHandle<TwilightDesktopApp>;

async fn trace(h: H, name: &str, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut images = Vec::new();
    loop {
        let (s,img)=cx.update_window(h.into(),|_,w,cx|{
            anyhow::ensure!(w.is_visible()&&unsafe{GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap());
            w.refresh();w.draw(cx).clear(cx);
            let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut rows=serde_json::Map::new();
            for (key,s) in &a.values{
                if let Some(id)=key.strip_prefix("notice-motion-") && let Ok(v)=serde_json::from_str::<Value>(s) && v["frame"]==w.layout_pass(){rows.insert(id.into(),v);}
            }
            let s=json!({"rows":rows,"ms":start.elapsed().as_secs_f64()*1000.,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scale":w.scale_factor()});
            Ok::<_,anyhow::Error>((s,w.render_to_image()?))
        })??;
        images.push((s, img));
        if start.elapsed() >= Duration::from_millis(680) && images.len() > 3 {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(6))
            .await;
    }
    let mut rows = vec![];
    for (i, (mut s, img)) in images.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        img.save(out.join(&file))?;
        s["file"] = file.into();
        rows.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&rows)?,
    )?;
    Ok(rows)
}
fn push(h: H, req: GlobalNoticeRequest, cx: &mut AsyncApp) -> anyhow::Result<u64> {
    h.update(cx, |v, _, cx| {
        let message = req.message.clone();
        v.push_global_notice(req, cx);
        v.notice_store
            .active
            .iter()
            .find(|n| n.message == message)
            .map(|n| n.id)
            .ok_or_else(|| anyhow::anyhow!("notice not shown"))
    })?
}
fn button(h: H, id: u64, press: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let key = format!("notice-motion-{id}");
        let [x, y, wd, ht] = a
            .elements
            .get(&key)
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("no notice {key}"))?;
        let head = if press {
            "notice-action-"
        } else {
            "notice-dismiss-"
        };
        let b = a
            .elements
            .iter()
            .filter(|(k, _)| k.starts_with(head))
            .filter_map(|(_, b)| b.first())
            .find(|b| b[0] >= x && b[0] <= x + wd && b[1] >= y && b[1] <= y + ht)
            .ok_or_else(|| anyhow::anyhow!("no {head} within {:?}", [x, y, wd, ht]))?;
        let position = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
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
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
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
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(cx, |v, w, cx| {
        v.sync_shell_chrome(cx);
        v.notice_store.clear_active_for_dnd();
        crate::capture::present_motion_fixture(w, 1264., 727.)
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(450))
        .await;
    let msg = |kind, text: &'static str| GlobalNoticeRequest::new(kind, text).sticky(true);
    let count = Arc::new(AtomicUsize::new(0));
    let called = count.clone();
    let a = push(h, msg(ToastKind::Info, "歌曲已加入播放队列"), cx)?.to_string();
    let b = push(
        h,
        msg(ToastKind::Success, "歌单导出完成").action("查看", move |_, _| {
            called.fetch_add(1, Ordering::SeqCst);
        }),
        cx,
    )?
    .to_string();
    let c = push(h, msg(ToastKind::Warning, "找不到部分本地文件"), cx)?.to_string();
    let enter = trace(h, "insert", out, cx).await?;
    let mid = |f: &Value, id: &str| {
        f["rows"][id]["pose"][2]
            .as_f64()
            .is_some_and(|a| a > 0.01 && a < 0.99)
    };
    anyhow::ensure!(
        enter.iter().any(|f| mid(f, &b))
            && enter.last().unwrap()["rows"].as_object().unwrap().len() == 3,
        "insertion did not animate"
    );
    button(h, a.parse()?, false, cx)?;
    let reflow = trace(h, "reflow", out, cx).await?;
    anyhow::ensure!(
        reflow
            .iter()
            .any(|f| f["rows"][&a]["live"] == false && mid(f, &a))
            && reflow
                .iter()
                .any(|f| f["rows"][&b]["pose"][1].as_f64().is_some_and(|y| y > 0.5)),
        "missing leave or survivor reflow"
    );
    button(h, b.parse()?, true, cx)?;
    trace(h, "action", out, cx).await?;
    anyhow::ensure!(count.load(Ordering::SeqCst) == 1);
    button(h, c.parse()?, false, cx)?;
    let last = trace(h, "last", out, cx).await?;
    anyhow::ensure!(
        last.iter()
            .any(|f| mid(f, &c) && f["rows"][&c]["live"] == false)
            && last.last().unwrap()["rows"].as_object().unwrap().is_empty(),
        "last row did not fade or release"
    );
    for (name, mode) in [
        ("reduced", twilight_core::MotionPreference::Reduced),
        ("off", twilight_core::MotionPreference::Off),
    ] {
        rt.app().update_settings(|s| s.motion_preference = mode)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        let id = push(h, msg(ToastKind::Info, "通知状态"), cx)?.to_string();
        let f = trace(h, &format!("{name}-enter"), out, cx).await?;
        anyhow::ensure!(
            f.iter().all(|s| s["rows"][&id]["pose"]
                .as_array()
                .is_none_or(|v| v[0] == 0. && v[1] == 0.))
                && (name != "off" || !f.iter().any(|s| mid(s, &id)))
        );
        button(h, id.parse()?, false, cx)?;
        trace(h, &format!("{name}-leave"), out, cx).await?;
    }
    let mut req = GlobalNoticeRequest::new(ToastKind::Info, "计时结束后自动关闭");
    req.duration_ms = Some(2500);
    let id = push(h, req, cx)?;
    // The previous dismiss button was at the top right; keep this new notice hovered.
    let s = trace(h, "timer", out, cx).await?;
    let r = &s.last().unwrap()["rows"][id.to_string()]["bounds"];
    let pos = gpui::point(
        px(r[0].as_f64().unwrap() as f32 + 6.),
        px(r[1].as_f64().unwrap() as f32 + 6.),
    );
    let mv = |p, cx: &mut AsyncApp| {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                cx,
            );
        })
    };
    mv(pos, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(2750))
        .await;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .notice_store
            .active
            .iter()
            .any(|n| n.id == id))?,
        "hover did not pause real timer"
    );
    mv(gpui::point(px(650.), px(450.)), cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(2700))
        .await;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .notice_store
            .active
            .iter()
            .all(|n| n.id != id))?,
        "timer did not resume"
    );
    fs::write(
        out.join("notice-result.json"),
        serde_json::to_vec_pretty(
            &json!({"actionRuns":count.load(Ordering::SeqCst),"hoverPausesTimeout":true,"dismissed":[a,b,c]}),
        )?,
    )?;
    Ok(())
}
