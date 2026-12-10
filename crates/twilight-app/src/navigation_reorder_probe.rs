use super::*;

fn mouse(h: H, id: &str, phase: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let m = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let r = m.get(id).and_then(|b| b.first()).ok_or_else(|| {
            anyhow::anyhow!(
                "{id}: {:?}",
                m.keys()
                    .filter(|x| x.starts_with("navigation-drag-"))
                    .collect::<Vec<_>>()
            )
        })?;
        let p = gpui::point(px(r[0] + r[2] / 2.), px(r[1] + r[3] / 2.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                pressed_button: (phase != "down").then_some(gpui::MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        if phase == "down" {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        if phase == "up" {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let (state, img) = cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        a.values.remove("navigation-drag");
        w.refresh();
        w.draw(cx).clear(cx);
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let v = audit
            .values
            .get("navigation-drag")
            .map(|v| serde_json::from_str::<Value>(v))
            .transpose()?;
        Ok::<_, anyhow::Error>((
            json!({"visual":v,"scale":w.scale_factor(),"rows":audit.values.iter().filter_map(|(k,v)|Some((k.strip_prefix("nav-row-motion:")?,serde_json::from_str::<Value>(v).ok()?))).collect::<std::collections::BTreeMap<_,_>>()}),
            w.render_to_image()?,
        ))
    })??;
    let mut state = state;
    state["draft"] = h.update(cx, |app, _, cx| {
        json!(
            app.dialogs_host
                .read(cx)
                .model
                .navigation_editor
                .draft
                .order
        )
    })?;
    state["file"] = format!("{name}.png").into();
    img.save(out.join(format!("{name}.png")))?;
    Ok(state)
}
pub(super) async fn exercise(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, "nav-tool-edit-pages", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(330))
        .await;
    let initial = capture(h, out, "initial", cx).await?;
    let a = initial["draft"].as_array().unwrap().clone();
    let source = a[0].as_str().unwrap();
    let dest = a[2].as_str().unwrap();
    let id = format!("navigation-drag-{source}");
    let to = format!("navigation-drag-{dest}");
    let mut frames = vec![initial];
    for (stage, cancel) in [("cancel", true), ("drop", false)] {
        mouse(h, &id, "down", cx)?;
        frames.push(capture(h, out, &format!("{stage}-held"), cx).await?);
        mouse(h, &to, "move", cx)?;
        for i in 0..5 {
            let f = capture(h, out, &format!("{stage}-moving-{i}"), cx).await?;
            anyhow::ensure!(
                f["draft"] == json!(a)
                    && f["visual"]["id"] == source
                    && f["visual"]["layer"] == true,
                "{stage} changed the draft during drag: {f}"
            );
            frames.push(f);
            cx.background_executor()
                .timer(Duration::from_millis(28))
                .await;
        }
        anyhow::ensure!(
            frames.last().unwrap()["visual"]["over"] == dest,
            "wrong projected slot"
        );
        if cancel {
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse("escape")?, cx);
                Ok::<_, anyhow::Error>(())
            })??;
        }
        mouse(h, &to, "up", cx)?;
        if cancel {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog.is_none())?, "Escape did not dismiss the editor");
            click(h,"nav-tool-edit-pages",cx)?;
        }else{
            let mut rolling=false;
            for i in 0..6{
                let f=capture(h,out,&format!("drop-release-{i}"),cx).await?;
                rolling |= f["draft"][2]==source && f["rows"][source]["dy"].as_f64().is_some_and(|v|v.abs()>0.6);
                frames.push(f);cx.background_executor().timer(Duration::from_millis(14)).await;
            }
            anyhow::ensure!(rolling,"draft moved without a settling frame");
        }
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        let end = capture(h, out, &format!("{stage}-settled"), cx).await?;
        anyhow::ensure!(end["visual"].is_null());
        if cancel {
            anyhow::ensure!(end["draft"] == json!(a));
        } else {
            anyhow::ensure!(end["draft"][2] == source);
        }
        frames.push(end);
    }
    fs::write(
        out.join("reorder.json"),
        serde_json::to_vec_pretty(&frames)?,
    )?;
    Ok(())
}
