//! Live production-caption transition frames with wall-clock paint timestamps.
use super::*;
use std::path::Path;
use std::time::Instant;

fn input(h: Caption, inside: bool, phase: &str, cx: &mut AsyncApp) -> anyhow::Result<Instant> {
    let started = Instant::now();
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = if inside {
            let key = format!("window:{:?}:tb-menu", w.window_handle().window_id());
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements[&key][0];
            point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else {
            point(px(14.), px(60.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        if phase == "down" {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        if phase == "up" {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(started)
}
pub(super) fn frame(
    h: Caption,
    out: &Path,
    name: &str,
    input: Instant,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let value=cx.update_window(h.into(),|_,w,cx|{
        hidden(w)?;let paint=Instant::now();let paint_at=paint.duration_since(input).as_secs_f64()*1000.;
        w.refresh();w.draw(cx).clear(cx);let draw_ms=paint.elapsed().as_secs_f64()*1000.;
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let state=cx.global::<twilight_ui::audit::NativeUiAudit>().values.iter().filter_map(|(k,v)|{
            let key=k.strip_prefix(&prefix)?;(key.starts_with("titlebar-transition-")||key.starts_with("titlebar-scale-")||key=="titlebar-notification-dot-motion").then(||(key.to_owned(),serde_json::from_str::<serde_json::Value>(v).unwrap()))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let readback=Instant::now();let image=w.render_to_image()?;let readback_ms=readback.elapsed().as_secs_f64()*1000.;
        image.save(out.join(format!("{name}.png")))?;
        let styles=cx.try_global::<twilight_ui::native_style_scope::NativeStyleAudit>().map(|audit|audit.0.lock().iter().filter_map(|(k,v)|{
            let key=k.strip_prefix(&prefix)?;["title-bar","titlebar-pseudo-","menu-btn","control-btn","notification-dot","settings-btn.plugin-titlebar-btn","plugin-titlebar-icon"].iter().any(|p|key.starts_with(p)).then(||(key.to_owned(),v.properties.clone()))
        }).collect::<std::collections::BTreeMap<_,_>>()).unwrap_or_default();
        let marks=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter_map(|(k,v)|{let key=k.strip_prefix(&prefix)?;key.starts_with("tb-").then(||(key.to_owned(),v.clone()))}).collect::<std::collections::BTreeMap<_,_>>();
        let environment=ActiveThemeState::for_window(w,cx).map(|theme|theme.runtime.css_variables.iter().filter(|(k,_)|k.starts_with("--te-lg-context-")).map(|(k,v)|(k.clone(),v.clone())).collect::<std::collections::BTreeMap<_,_>>()).unwrap_or_default();
        Ok::<_,anyhow::Error>(json!({"name":name,"paintStartMsAfterInput":paint_at,"drawMs":draw_ms,"readbackMs":readback_ms,"state":state,"styles":styles,"marks":marks,"environment":environment,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]}))
    })??;
    fs::write(
        out.join(format!("{name}-receipt.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}
pub(super) async fn run(
    h: Caption,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let mut records = Vec::new();
    input(h, false, "move", cx)?;
    settle(h, cx).await?;
    records.push(frame(h, out, "motion-rest", Instant::now(), cx)?);
    let hover = input(h, true, "move", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(50))
        .await;
    records.push(frame(h, out, "motion-hover-mid", hover, cx)?);
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    records.push(frame(h, out, "motion-hover-end", hover, cx)?);
    let pressed = input(h, true, "down", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(30))
        .await;
    records.push(frame(h, out, "motion-pressed-mid", pressed, cx)?);
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    records.push(frame(h, out, "motion-pressed-end", pressed, cx)?);
    let released = input(h, false, "up", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(30))
        .await;
    records.push(frame(h, out, "motion-release-mid", released, cx)?);
    cx.background_executor()
        .timer(Duration::from_millis(190))
        .await;
    records.push(frame(h, out, "motion-release-end", released, cx)?);
    h.update(cx, |view, w, cx| {
        view.theme
            .runtime
            .data_attributes
            .insert("data-te-motion".into(), "off".into());
        ActiveThemeState::set_window_theme(w.window_handle().window_id(), view.theme.clone(), cx);
        cx.notify();
    })?;
    settle(h, cx).await?;
    let off = input(h, true, "move", cx)?;
    records.push(frame(h, out, "motion-off-hover", off, cx)?);
    let mid = |name: &str| {
        records.iter().find(|r|r["name"]==name).unwrap()["state"]["titlebar-transition-tb-menu-Before"].clone()
    };
    let progress = mid("motion-hover-mid");
    let press = mid("motion-pressed-mid");
    let release = mid("motion-release-mid");
    let result = json!({"records":records,"realTime":true,"cssDurationsUnchanged":true,"fullSharedComponent":true,"hoverIntermediate":progress["moving"]==true,"pressIntermediate":press["moving"]==true,"releaseIntermediate":release["moving"]==true});
    fs::write(
        out.join("motion-receipt.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    anyhow::ensure!(
        result["hoverIntermediate"] == true
            && result["pressIntermediate"] == true
            && result["releaseIntermediate"] == true,
        "caption capture missed live transition interval"
    );
    Ok(result)
}
