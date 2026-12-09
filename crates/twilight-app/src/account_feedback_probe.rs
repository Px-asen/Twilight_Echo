//! Real local form submission with synthetic credentials, plus a pointer at a
//! moving row's bottom edge. Use the same CSS elapsed phases as the Vue fixture.
use super::*;
fn send_at(h: H, p: gpui::Point<gpui::Pixels>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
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
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: p,
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    Ok(())
}
fn type_text(h: H, id: &str, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        for ch in value.chars() {
            w.dispatch_keystroke(
                gpui::Keystroke {
                    key: ch.to_string(),
                    key_char: Some(ch.to_string()),
                    modifiers: Default::default(),
                },
                cx,
            );
        }
    })?;
    Ok(())
}
fn snap(h: H, out: &Path, name: &str, ms: f32, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let (s,image)=cx.update_window(h.into(),|_,w,cx|{
    anyhow::ensure!(w.is_visible()&&unsafe{GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap());
    if ms >= 0. {cx.set_global(CaptureTime(ms));}
    let a=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
    for key in ["account-picker-poses","account-profile-pose","account-success-pose"] {a.values.remove(key);}
    w.refresh();w.draw(cx).clear(cx);
    let a=cx.global::<twilight_ui::audit::NativeUiAudit>();let v=|id:&str|a.values.get(id).and_then(|s|serde_json::from_str::<Value>(s).ok());
    Ok::<_,anyhow::Error>((json!({"ms":ms,"rows":v("account-picker-poses"),"profile":v("account-profile-pose"),"success":v("account-success-pose"),"saved":a.elements.get("accounts-provider-harbor-saved")}),w.render_to_image()?))
 })??;
    image.save(out.join(format!("{name}.png")))?;
    Ok(s)
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    resize(h, 1056., 728., cx).await?;
    h.update(cx, |a, _, cx| a.show_accounts(None, false, cx))?;
    wait(h, "list", cx).await?;
    let started = Instant::now();
    while cx.update_window(h.into(),|_,w,cx|twilight_ui::content_switch::entering(w,cx,"main-route-motion","@login"))? {
        anyhow::ensure!(started.elapsed() < Duration::from_secs(4), "outer account page never settled");
        cx.background_executor().timer(Duration::from_millis(40)).await;
    }
    let mut cases = serde_json::Map::new();
    for (name, t) in [("rows-90", 90.), ("rows-600", 600.), ("rows-edge", 90.)] {
        cases.insert(name.into(), snap(h, out, name, t, cx)?);
    }
    let b = |k: &str| -> anyhow::Result<[f32; 4]> {
        Ok(serde_json::from_value(cases[k]["saved"][0].clone())?)
    };
    let ed = b("rows-edge")?;
    let end = b("rows-600")?;
    let point = gpui::point(px(ed[0] + ed[2] * 0.5), px(ed[1] + ed[3] - 1.));
    anyhow::ensure!(
        f32::from(point.y) > end[1] + end[3],
        "sample did not move row edge: {ed:?} vs {end:?}"
    );
    send_at(h, point, cx)?;
    wait(h, "profile", cx).await?;
    for t in [90, 600] {
        let n = format!("profile-{t}");
        cases.insert(n.clone(), snap(h, out, &n, t as f32, cx)?);
    }
    click(h, "accounts-back", cx)?;
    wait(h, "list", cx).await?;
    snap(h, out, "rows-before-form", 600., cx)?;
    click(h, "accounts-provider-harbor-form", cx)?;
    for _ in 0..30 {
        let stage = h.update(cx, |a, _, cx| {
            a.provider_accounts.read(cx).observed()["page"].clone()
        })?;
        if stage == "notice" {
            click(h, "accounts-notice-accept", cx)?;
            break;
        }
        if stage == "server" {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
    }
    wait(h, "server", cx).await?;
    for (id, text) in [
        ("accounts-server-url", "https://music.example.test/jellyfin"),
        ("accounts-server-user", "listener"),
        ("accounts-server-password", "demo-only"),
    ] {
        type_text(h, id, text, cx)?;
    }
    cx.update(|cx| {cx.remove_global::<CaptureTime>();});
    click(h, "accounts-server-submit", cx)?;
    wait(h, "success", cx).await?;
    let live=Instant::now();
    for (name, after) in [("live-early",180),("live-later",520)] {
        let rest=Duration::from_millis(after).saturating_sub(live.elapsed());
        cx.background_executor().timer(rest).await;
        let mut data=snap(h,out,name,-1.,cx)?;
        data["observedMs"]=json!(live.elapsed().as_millis());
        cases.insert(name.into(),data);
    }
    let before=cases["live-early"]["success"]["circle"].as_f64().unwrap_or(-1.);
    let after=cases["live-later"]["success"]["circle"].as_f64().unwrap_or(153.);
    anyhow::ensure!(before>after && before<152. && after>=0.,"wall-clock stroke did not advance: {before}->{after}");
    for t in [0, 320, 650, 1000] {
        let n = format!("success-{t}");
        cases.insert(n.clone(), snap(h, out, &n, t as f32, cx)?);
    }
    rt.app().update_settings(|s| s.motion_preference=twilight_core::MotionPreference::Off)?;
    h.update(cx,|a,_,cx|a.sync_shell_chrome(cx))?;
    cases.insert("success-off".into(),snap(h,out,"success-off",1000.,cx)?);
    let start=Instant::now();
    while h.update(cx,|a,_,_|a.accounts_open())? {
        anyhow::ensure!(start.elapsed()<Duration::from_secs(5),"sign-in completion did not leave account page");
        cx.background_executor().timer(Duration::from_millis(45)).await;
    }
    let val = |t: &str, k: &str| cases[t]["success"][k].as_f64().unwrap_or(-1.);
    anyhow::ensure!(
        val("success-0", "circle") >= 151.
            && val("success-320", "circle") > 0.
            && val("success-320", "circle") < 152.
            && val("success-320", "tick") >= 35.
            && val("success-650", "tick") > 0.
            && val("success-650", "tick") < 36.
            && val("success-1000", "tick") == 0.
            && val("success-off", "circle") == 152.
            && val("success-off", "tick") == 36.,
        "wrong source stroke handoff: {cases:?}"
    );
    anyhow::ensure!(
        cases["profile-90"]["profile"][0]
            .as_f64()
            .is_some_and(|n| n > 0.)
            && cases["profile-600"]["profile"][0] == 0.
    );
    fs::write(
        out.join("account-feedback.json"),
        serde_json::to_vec_pretty(
            &json!({"completed":true,"returnedAfterSuccess":true,"edge":[point.x.as_f32(),point.y.as_f32()],"cases":cases}),
        )?,
    )?;
    Ok(())
}
