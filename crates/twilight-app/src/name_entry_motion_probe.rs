use super::*;
fn key(h: H, key: &'static str, text: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let mut k = gpui::Keystroke::parse(key)?;
        k.key_char = text.map(Into::into);
        w.dispatch_keystroke(k.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut captures = Vec::new();
    loop {
        let (state, img) = cx.update_window(h.into(), |_, w, cx| {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .remove("playlist-name-motion");
            w.refresh();
            w.draw(cx).clear(cx);
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let state = audit
                .values
                .get("playlist-name-motion")
                .and_then(|v| serde_json::from_str::<Value>(v).ok());
            let bounds = audit
                .elements
                .get("dlg-text-input")
                .and_then(|b| b.first())
                .ok_or_else(|| anyhow::anyhow!("missing aggregate name field"))?;
            let s = w.scale_factor();
            let mut image = w.render_to_image()?;
            let crop = image::imageops::crop(
                &mut image,
                ((bounds[0] - 2.) * s) as u32,
                ((bounds[1] - 8.) * s) as u32,
                ((bounds[2] + 4.) * s) as u32,
                ((bounds[3] + 16.) * s) as u32,
            )
            .to_image();
            Ok::<_, anyhow::Error>((
                json!({"ms":start.elapsed().as_secs_f64()*1000.,"motion":state}),
                crop,
            ))
        })??;
        captures.push((state, img));
        if start.elapsed() > Duration::from_millis(400) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    let mut rows = vec![];
    for (i, (mut state, img)) in captures.into_iter().enumerate() {
        let f = format!("name-{name}-{i:02}.png");
        img.save(out.join(&f))?;
        state["file"] = f.into();
        rows.push(state)
    }
    fs::write(
        out.join(format!("name-{name}.json")),
        serde_json::to_vec_pretty(&rows)?,
    )?;
    Ok(rows)
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx, |v, _, cx| v.navigate_to_page("playlists", cx))?;
    cx.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    click(h, "pl-new-agg-btn", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(320))
        .await;
    key(h, "a", Some("AXe\u{301}"), cx)?;
    let a = capture(h, out, "add", cx).await?;
    anyhow::ensure!(
        a.iter().any(
            |f| f["motion"]["ink"].as_array().is_some_and(|v| v.len() == 3
                && v.iter()
                    .any(|g| g[2].as_f64().is_some_and(|a| a > 0. && a < 0.99)))
        ),
        "insertion not painted by grapheme"
    );
    key(h, "home", None, cx)?;
    key(h, "right", None, cx)?;
    key(h, "a", Some("👩‍👩‍👦"), cx)?;
    let a = capture(h, out, "middle", cx).await?;
    anyhow::ensure!(
        a.iter().any(|f| f["motion"]["moves"].as_u64() == Some(2)
            && f["motion"]["ink"].as_array().is_some_and(|v| v.len() == 4)),
        "suffix did not move as two preserved graphemes"
    );
    key(h, "backspace", None, cx)?;
    let a = capture(h, out, "delete", cx).await?;
    anyhow::ensure!(
        a.iter().any(|f| f["motion"]["leave"] == 1) && a.last().unwrap()["motion"].is_null()
    );
    let value = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.playlist_name_input.clone()
    })?;
    anyhow::ensure!(value == "AXe\u{301}", "unintended edit: {value}");
    let paste = "界".repeat(61);
    key(h, "ctrl-a", None, cx)?;
    key(h, "a", Some(&paste), cx)?;
    anyhow::ensure!(
        capture(h, out, "long", cx)
            .await?
            .iter()
            .all(|f| f["motion"].is_null())
    );
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Reduced)?;
    h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
    key(h, "ctrl-a", None, cx)?;
    key(h, "a", Some("名字"), cx)?;
    anyhow::ensure!(
        capture(h, out, "reduced", cx)
            .await?
            .iter()
            .all(|f| f["motion"].is_null())
    );
    key(h, "escape", None, cx)?;
    Ok(())
}
