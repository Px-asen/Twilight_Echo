//! Exercise the native network form without creating a remote connection.
use super::*;
use gpui::{prelude::*, *};
use serde_json::Value;
use std::path::Path;
use twilight_shell::hub_pages::{NetworkAuthKind, NetworkProtocolKind};
#[path="network_page_probe.rs"] mod page;

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
        use windows::Win32::UI::WindowsAndMessaging::*;
        anyhow::ensure!(
            w.is_visible()
                && unsafe { IsWindowVisible(hwnd).as_bool() && GetForegroundWindow() != hwnd }
        );
        let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        a.values.clear();
        a.elements.clear();
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn state(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c, |app, w, cx| {
        let shared = app.shared.lock().unwrap();
        let form = &shared.network_sources.form;
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"form":form, "loading":shared.network_sources.loading, "profiles":shared.network_sources.profiles.len(),
            "motion":audit.values.get("surface-motion-network-create-form").and_then(|v|serde_json::from_str::<Value>(v).ok()),
            "viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "rects":audit.elements.iter().filter(|(k,_)|k.starts_with("net-")).collect::<std::collections::BTreeMap<_,_>>()})
    }).map_err(Into::into)
}
fn click(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = a
            .elements
            .get(id)
            .and_then(|v| v.first())
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(
            p.y > px(40.) && p.y < w.viewport_size().height - px(42.),
            "{id} outside viewport {b:?}"
        );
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
fn text(h: H, id: &str, value: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let e = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs
            .iter()
            .find_map(|(k, e)| k.ends_with(id).then(|| e.upgrade()).flatten())
            .ok_or_else(|| anyhow::anyhow!("missing input {id}"))?;
        e.update(cx, |e, cx| {
            let n = e.text_length_utf16(w, cx).unwrap();
            e.focus_native_range(0..n, w, cx);
            e.replace_text_in_range(Some(0..n), value, w, cx);
        });
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn key(h: H, value: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let keystroke = Keystroke::parse(value)?;
        w.dispatch_keystroke(keystroke.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn samples(h: H, c: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = std::time::Instant::now();
    let mut frames = vec![];
    loop {
        draw(h, c)?;
        let mut s = state(h, c)?;
        s["ms"] = json!(start.elapsed().as_millis());
        frames.push(s);
        if start.elapsed().as_millis() >= 260 {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    Ok(frames)
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|c|{
        let result=async {
            rt.app().update_settings(|s|s.motion_preference=twilight_core::MotionPreference::Full)?;
            h.update(c,|app,w,cx| {
                app.set_active_tool(None,cx);app.navigate_to_page("network",cx);
                crate::capture::present_motion_fixture(w,1264.,850.)
            })??;
            crate::app_controller::navigation_motion_probe::resize(h,1264.,850.,c).await?;
            for _ in 0..30 {draw(h,c)?;if state(h,c)?["loading"]==false{break}c.background_executor().timer(Duration::from_millis(40)).await;}
            let initial=state(h,c)?;anyhow::ensure!(initial["loading"]==false && initial["profiles"]==0 && initial["motion"].is_null());
            if std::env::var_os("TWILIGHT_GPUI_NETWORK_PAGE").is_some(){return page::run(h,&rt,&out,c).await;}
            let mut series=serde_json::Map::new();
            click(h,"net-top-add",c)?;
            let enter=samples(h,c).await?;
            anyhow::ensure!(enter.iter().any(|f|f["motion"]["pose"][0].as_f64().is_some_and(|v|v>0.01&&v<0.99)),"missing enter opacity");
            anyhow::ensure!(enter.iter().any(|f|f["motion"]["pose"][1].as_f64().is_some_and(|v|v<0.&&v>-4.)),"missing upward enter transform");
            series.insert("enter".into(),json!(enter));
            shot(h,c,&out,"expanded")?;
            text(h,"net-in-port","443",c)?;let _=samples(h,c).await?;
            key(h,"up",c)?;let _=samples(h,c).await?;anyhow::ensure!(state(h,c)?["form"]["portInput"]=="444");
            text(h,"net-in-port","65535",c)?;let _=samples(h,c).await?;
            key(h,"up",c)?;let _=samples(h,c).await?;anyhow::ensure!(state(h,c)?["form"]["portInput"]=="65535");
            text(h,"net-in-port","",c)?;let _=samples(h,c).await?;anyhow::ensure!(state(h,c)?["form"]["portInput"]=="");
            text(h,"net-in-name","试听网络源",c)?;let _=samples(h,c).await?;
            click(h,"net-protocol-trigger",c)?;let _=samples(h,c).await?;
            let options=state(h,c)?;anyhow::ensure!((0..8).all(|i|options["rects"].get(format!("net-protocol-opt-{i}")).is_some()),"protocol menu not complete");
            shot(h,c,&out,"protocol")?;
            click(h,"net-protocol-opt-3",c)?;let _=samples(h,c).await?;
            anyhow::ensure!(h.update(c,|app,_,_|app.shared.lock().unwrap().network_sources.form.protocol)?==NetworkProtocolKind::Sftp);
            click(h,"net-auth-trigger",c)?;let _=samples(h,c).await?;
            let choices=state(h,c)?;anyhow::ensure!((0..3).all(|i|choices["rects"].get(format!("net-auth-opt-{i}")).is_some()));
            click(h,"net-auth-opt-1",c)?;let _=samples(h,c).await?;
            text(h,"net-in-user","listener",c)?;text(h,"net-in-pass","fixture-secret",c)?;let _=samples(h,c).await?;
            shot(h,c,&out,"password")?;
            click(h,"net-auth-trigger",c)?;let _=samples(h,c).await?;click(h,"net-auth-opt-2",c)?;let _=samples(h,c).await?;
            let key_form=state(h,c)?;anyhow::ensure!(key_form["rects"].get("net-in-user").is_none());
            text(h,"net-in-key","C:\\fixture\\id_ed25519",c)?;text(h,"net-in-passphrase","fixture-passphrase",c)?;let _=samples(h,c).await?;
            shot(h,c,&out,"private-key")?;
            click(h,"net-auth-trigger",c)?;let _=samples(h,c).await?;click(h,"net-auth-opt-1",c)?;let _=samples(h,c).await?;
            anyhow::ensure!(h.update(c,|app,_,_|app.shared.lock().unwrap().network_sources.form.password.clone())?=="fixture-secret");
            click(h,"net-top-add",c)?;let leave=samples(h,c).await?;
            anyhow::ensure!(leave.iter().any(|f|f["motion"]["live"]==false&&f["motion"]["pose"][0].as_f64().is_some_and(|v|v>0.&&v<1.)));
            anyhow::ensure!(leave.iter().filter(|f|f["motion"]["live"]==false).all(|f|f["rects"].get("net-auth-trigger").is_none()),"leaving form retained live inputs");
            anyhow::ensure!(leave.last().unwrap()["motion"].is_null());series.insert("leave".into(),json!(leave));
            click(h,"net-top-add",c)?;let _=samples(h,c).await?;
            let resumed=state(h,c)?;anyhow::ensure!(resumed["form"]["name"]=="试听网络源");
            anyhow::ensure!(h.update(c,|app,_,_|{let s=app.shared.lock().unwrap();s.network_sources.form.password=="fixture-secret"&&s.network_sources.form.passphrase=="fixture-passphrase"&&s.network_sources.form.auth_kind==NetworkAuthKind::Password})?);
            shot(h,c,&out,"resumed")?;
            key(h,"enter",c)?;let _=samples(h,c).await?;
            anyhow::ensure!(state(h,c)?["form"]["showCreateForm"]==false,"Enter did not close focused form trigger");
            key(h,"enter",c)?;let _=samples(h,c).await?;
            anyhow::ensure!(state(h,c)?["form"]["showCreateForm"]==true,"Enter did not reopen focused form trigger");
            for (name,pref) in [("reduced",twilight_core::MotionPreference::Reduced),("off",twilight_core::MotionPreference::Off)] {
                rt.app().update_settings(|s|s.motion_preference=pref)?;
                h.update(c,|app,_,cx|{app.apply_theme_and_menu(twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,twilight_theme::ThemeMode::Light,false,cx);app.sync_shell_chrome(cx);})?;
                let _=samples(h,c).await?;click(h,"net-top-add",c)?;let close=samples(h,c).await?;
                click(h,"net-top-add",c)?;let open=samples(h,c).await?;
                for frames in [&close,&open] {anyhow::ensure!(frames.iter().filter(|f|!f["motion"].is_null()).all(|f|f["motion"]["pose"][1]==0.),"{name} still translates");}
                if name=="off" {anyhow::ensure!(open.iter().filter(|f|!f["motion"].is_null()).all(|f|f["motion"]["pose"][0]==1.));}
                series.insert(name.into(),json!({"open":open,"close":close}));
            }
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"protocolOptions":8,"authOptions":3,"draftRetained":true,"credentialsRetained":true,"noConnections":true,"resumed":resumed,"sequence":series}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result {let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,c,&out,"failure");}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|cx|cx.quit());
    }).detach();
}
