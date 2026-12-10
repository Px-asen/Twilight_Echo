use super::*;
#[path = "history_layout_probe.rs"]
mod layout;
#[path = "metadata_soft_button_probe.rs"]
mod soft;
use gpui::{AsyncApp, PlatformInput};
use serde_json::{Value, json};
use std::time::Instant;
use twilight_ui::overlays::{GlobalNoticeRequest, ToastKind};
use twilight_ui::workspaces::settings_workspace::SettingsSectionKey;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

async fn trace(h: H, name: &str, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut frames = Vec::new();
    loop {
        let (v,img)=cx.update_window(h.into(),|_,w,cx|{anyhow::ensure!(w.is_visible()&&unsafe{GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap());
            w.refresh();w.draw(cx).clear(cx);let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut v=serde_json::Map::new();
            for (k,s) in &a.values{
                if let Some(id)=k.strip_prefix("surface-motion-") && let Ok(p)=serde_json::from_str::<Value>(s) && p["frame"]==w.layout_pass(){v.insert(id.into(),p);}
            }
            let pos=|k:&str|a.elements.get(k).and_then(|bs|bs.first()).copied();
            Ok::<_,anyhow::Error>((json!({"rows":v,"trigger":pos("music-metadata-toggle"),"next":pos("settings-scan-toggle"),"ms":start.elapsed().as_secs_f64()*1000.}),w.render_to_image()?))
        })??;
        frames.push((v, img));
        if start.elapsed() >= Duration::from_millis(620) && frames.len() >= 5 {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    }
    let mut states = vec![];
    for (i, (mut v, img)) in frames.into_iter().enumerate() {
        let f = format!("{name}-{i:02}.png");
        img.save(out.join(&f))?;
        v["file"] = f.into();
        states.push(v);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&states)?,
    )?;
    Ok(states)
}
async fn delay(ms: u64, cx: &mut AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}
/// An off-screen, non-foreground fixture doesn't receive the foreground frame cadence.
/// Wait for the real input queue and model rather than guessing an event took 90 ms.
async fn until(
    h: H,
    label: &str,
    check: impl Fn(&TwilightDesktopApp, &App) -> bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if h.update(cx, |v, _, cx| check(v, cx))? {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(3) {
            let state = h.update(cx, |v, _, cx| {
                let m = &v.dialogs_host.read(cx).model;
                (
                    m.task_center_open,
                    m.task_archive.filter().to_string(),
                    m.do_not_disturb,
                    v.notice_store.active.len(),
                    m.task_archive.notices.len(),
                )
            })?;
            anyhow::bail!("{label}: open/filter/DND/toasts/history {state:?}");
        }
        delay(16, cx).await;
    }
}
fn mid(frames: &[Value], id: &str, live: bool) -> bool {
    frames.iter().any(|v| {
        let r = &v["rows"][id];
        r["live"] == live
            && r["pose"][0]
                .as_f64()
                .is_some_and(|a| a > 0.001 && a < 0.999)
    })
}
fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::motion::click(h, id, cx)
}
fn setting(
    h: H,
    rt: &TwilightRuntime,
    mode: twilight_core::MotionPreference,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app().update_settings(|s| s.motion_preference = mode)?;
    h.update(cx, |v, w, cx| {
        v.sync_shell_chrome(cx);
        v.refresh_settings_projection();
        w.refresh();
    })?;
    Ok(())
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use twilight_core::MotionPreference as M;
    setting(h, rt, M::Full, cx)?;
    h.update(cx, |v, w, cx| {
        v.notice_store.clear_active_for_dnd();
        crate::capture::present_motion_fixture(w, 1264., 727.)?;
        w.refresh();
        Ok::<_, anyhow::Error>(())
    })??;
    delay(350, cx).await;
    if std::env::var_os("TWILIGHT_GPUI_METADATA_SOFT").is_some() {
        return soft::run(h, out, cx).await;
    }
    if std::env::var_os("TWILIGHT_GPUI_DISCLOSURE_LAYOUT").is_some() {
        return layout::run(h, out, cx).await;
    }
    let mut failures = Vec::new();
    macro_rules! check {
        ($cond:expr,$msg:expr) => {
            if !($cond) {
                failures.push($msg.to_string());
            }
        };
        ($cond:expr) => {
            if !($cond) {
                failures.push(stringify!($cond).to_string());
            }
        };
    }
    let center_test = async {
        click(h, "tb-notifications", cx)?;
        let opener = cx.update_window(h.into(), |_, w, cx| w.focused(cx))?;
        let a = trace(h, "center-open", out, cx).await?;
        check!(
            mid(&a, "task-center", true)
                && a.last().unwrap()["rows"]["task-center"]["pose"][0] == 1.,
            "missing panel entrance"
        );
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let invoked = calls.clone();
        h.update(cx, |v, _, cx| {
            for (kind, label) in [
                (ToastKind::Info, "歌曲已加入播放队列"),
                (ToastKind::Success, "歌单导出完成"),
                (ToastKind::Warning, "找不到部分本地文件"),
            ] {
                let mut req = GlobalNoticeRequest::new(kind, label).sticky(true);
                if kind == ToastKind::Success {
                    let count = invoked.clone();
                    req = req.action("查看", move |_, _| {
                        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    });
                }
                v.push_global_notice(req, cx);
            }
            cx.notify();
        })?;
        let a = trace(h, "records-enter", out, cx).await?;
        check!(
            a.iter().any(|v| v["rows"].as_object().is_some_and(|r| r
                .keys()
                .any(|k| k.starts_with("history-") && mid(&a, k, true)))),
            "records didn't enter"
        );
        if let Err(e) = click(h, "tc-notice-1-action", cx) {
            failures.push(e.to_string());
        } else {
            delay(90, cx).await;
            check!(
                calls.load(std::sync::atomic::Ordering::SeqCst) == 1,
                "history callback did not fire exactly once"
            );
        }
        click(h, "tc-filter-active", cx)?;
        let a = trace(h, "records-filter", out, cx).await?;
        check!(
            a.last().unwrap()["rows"]
                .as_object()
                .is_some_and(|r| !r.keys().any(|id| id.starts_with("history-"))),
            "filtered records still present"
        );
        click(h, "tc-close", cx)?;
        let a = trace(h, "center-leave", out, cx).await?;
        check!(
            mid(&a, "task-center", false) && a.last().unwrap()["rows"].get("task-center").is_none(),
            "missing panel leave"
        );
        let restored = cx.update_window(h.into(), |_, w, cx| w.focused(cx) == opener)?;
        check!(restored, "notification trigger did not regain focus");
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = center_test {
        failures.push(format!("center: {e}"));
    }
    let settings_test = async {
        h.update(cx, |v, w, cx| {
            if v.dialogs_host.read(cx).model.task_center_open {
                v.toggle_task_archive(cx);
            }
            v.set_active_tool(Some(TitleBarTool::Settings), cx);
            {
                let mut s = v.shared.lock().unwrap();
                s.settings_workspace.active_section = SettingsSectionKey::Library;
            }
            v.refresh_settings_projection();
            w.refresh();
            cx.notify();
        })?;
        delay(400, cx).await;
        // Reveal the real metadata group and its following Scan & Diagnostics card together.
        for _ in 0..3 {
            let y = cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                let b = cx
                    .global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get("music-metadata-toggle")
                    .and_then(|b| b.first())
                    .copied()
                    .ok_or_else(|| anyhow::anyhow!("missing metadata toggle"))?;
                if b[1] > 360. || b[1] < 70. {
                    w.dispatch_event(
                        PlatformInput::Scroll(gpui::ScrollEvent {
                            position: gpui::point(px(750.), px(360.)),
                            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(200. - b[1]))),
                            ..Default::default()
                        }),
                        cx,
                    );
                }
                Ok::<_, anyhow::Error>(b[1])
            })??;
            if (70. ..=360.).contains(&y) {
                break;
            }
            delay(55, cx).await;
        }
        click(h, "music-metadata-toggle", cx)?;
        let a = trace(h, "settings-enter", out, cx).await?;
        check!(mid(&a, "music-metadata", true), "missing disclosure entry");
        click(h, "music-metadata-toggle", cx)?;
        let a = trace(h, "settings-leave", out, cx).await?;
        check!(
            mid(&a, "music-metadata", false)
                && a.last().unwrap()["rows"].get("music-metadata").is_none(),
            "missing retained exit"
        );
        click(h, "music-metadata-toggle", cx)?;
        delay(47, cx).await;
        click(h, "music-metadata-toggle", cx)?;
        delay(27, cx).await;
        click(h, "music-metadata-toggle", cx)?;
        let a = trace(h, "settings-reverse", out, cx).await?;
        check!(a.last().unwrap()["rows"]["music-metadata"]["pose"][0] == 1.);
        setting(h, rt, M::Reduced, cx)?;
        click(h, "music-metadata-toggle", cx)?;
        let a = trace(h, "settings-reduced", out, cx).await?;
        check!(
            mid(&a, "music-metadata", false)
                && a.iter().all(|v| v["rows"]["music-metadata"]["pose"][1]
                    .as_f64()
                    .unwrap_or(0.)
                    == 0.)
        );
        setting(h, rt, M::Off, cx)?;
        click(h, "music-metadata-toggle", cx)?;
        let a = trace(h, "settings-off", out, cx).await?;
        check!(
            !mid(&a, "music-metadata", true)
                && a.last().unwrap()["rows"]["music-metadata"]["pose"][0] == 1.
        );
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = settings_test {
        failures.push(format!("settings: {e}"));
    }
    let quiet_test = async {
        click(h, "tb-notifications", cx)?;
        until(
            h,
            "reopen center",
            |v, cx| v.dialogs_host.read(cx).model.task_center_open,
            cx,
        )
        .await?;
        layout::settle(h, cx).await?;
        click(h, "tc-filter-all", cx)?;
        until(
            h,
            "all history",
            |v, cx| v.dialogs_host.read(cx).model.task_archive.filter() == "all",
            cx,
        )
        .await?;
        layout::settle(h, cx).await?;
        click(h, "tc-dnd", cx)?;
        until(
            h,
            "DND enabled",
            |v, cx| v.dialogs_host.read(cx).model.do_not_disturb,
            cx,
        )
        .await?;
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let action = count.clone();
        h.update(cx, |v, _, cx| {
            for text in ["静音时的请求", "静音时的新内容"] {
                let action = action.clone();
                v.push_global_notice(
                    GlobalNoticeRequest::new(ToastKind::Warning, text)
                        .dedupe_key("motion-quiet")
                        .action("处理", move |_, _| {
                            action.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }),
                    cx,
                );
            }
            let m = &v.dialogs_host.read(cx).model;
            anyhow::ensure!(
                m.do_not_disturb && v.notice_store.active.is_empty(),
                "DND {}, active {:?}",
                m.do_not_disturb,
                v.notice_store
                    .active
                    .iter()
                    .map(|n| n.message.clone())
                    .collect::<Vec<_>>()
            );
            anyhow::ensure!(
                m.task_archive
                    .notices
                    .iter()
                    .filter(|n| n.message.starts_with("静音时"))
                    .count()
                    == 1
            );
            Ok::<_, anyhow::Error>(())
        })??;
        until(
            h,
            "quiet row drawn",
            |v, cx| {
                v.dialogs_host
                    .read(cx)
                    .model
                    .task_archive
                    .notices
                    .iter()
                    .any(|n| n.message == "静音时的新内容")
            },
            cx,
        )
        .await?;
        layout::settle(h, cx).await?;
        click(h, "tc-notice-0-action", cx)?;
        until(
            h,
            "quiet callback",
            |_, _| count.load(std::sync::atomic::Ordering::SeqCst) > 0,
            cx,
        )
        .await?;
        anyhow::ensure!(
            count.load(std::sync::atomic::Ordering::SeqCst) == 1,
            "action from history without a live toast"
        );
        layout::settle(h, cx).await?;
        click(h, "tc-clear", cx)?;
        until(
            h,
            "clear history",
            |v, cx| {
                v.dialogs_host
                    .read(cx)
                    .model
                    .task_archive
                    .notices
                    .is_empty()
            },
            cx,
        )
        .await?;
        anyhow::ensure!(h.update(cx, |v, _, cx| {
            v.dialogs_host
                .read(cx)
                .model
                .task_archive
                .notices
                .is_empty()
        })?);
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = quiet_test {
        failures.push(format!("do-not-disturb/dedupe/clear: {e}"));
    }
    if !failures.is_empty() {
        fs::write(
            out.join("failures.json"),
            serde_json::to_vec_pretty(&failures)?,
        )?;
        anyhow::bail!("{}", failures.join("; "));
    }
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"settings":["enter","exit-retains-space","reverse","reduced","off"],"center":["popover","record-insertion","filter","empty","leave"]}),
        )?,
    )?;
    Ok(())
}
