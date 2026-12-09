//! Exercise the painted CTA with the actual button hitbox. A drag-off must not
//! advance; a release over the button advances once and disables the next step.
use super::*;
pub(super) async fn exercise(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update(|cx|cx.set_global(SkyCaptureTime(8000.)));
    h.update(cx, |a, _, cx| a.open_onboarding(cx))?;
    cx.background_executor()
        .timer(Duration::from_millis(700))
        .await;
    let button = cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = a
            .elements
            .get("onb-primary")
            .and_then(|a| a.first())
            .ok_or_else(|| anyhow::anyhow!("missing primary hitbox"))?;
        Ok::<_, anyhow::Error>(gpui::point(px(b[0] + b[2] * 0.5), px(b[1] + b[3] * 0.5)))
    })??;
    let outside = gpui::point(px(32.), px(160.));
    let mut states = serde_json::Map::new();
    let send = |t: &str, p, cx: &mut AsyncApp| {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                match t {
                    "move" => PlatformInput::MouseMove(MouseMoveEvent {
                        position: p,
                        ..Default::default()
                    }),
                    "down" => PlatformInput::MouseDown(MouseDownEvent {
                        button: gpui::MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    }),
                    _ => PlatformInput::MouseUp(MouseUpEvent {
                        button: gpui::MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    }),
                },
                cx,
            );
        })
    };
    for (k, ms) in [
        ("rest", 40),
        ("sweep", 42),
        ("hover", 650),
        ("pressed", 200),
        ("cancel", 650),
        ("disabled", 650),
    ] {
        match k {
            "sweep" => send("move", button, cx)?,
            "pressed" => send("down", button, cx)?,
            "cancel" => {
                send("move", outside, cx)?;
                send("up", outside, cx)?
            }
            "disabled" => {
                send("move", button, cx)?;
                send("down", button, cx)?;
                send("up", button, cx)?
            }
            _ => {}
        };
        cx.background_executor()
            .timer(Duration::from_millis(ms))
            .await;
        let (mut data, img) = cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut d: Value = serde_json::from_str(&a.values["welcome-primary"])?;
            d["box"] = json!(a.elements.get("onb-primary"));
            Ok::<_, anyhow::Error>((d, w.render_to_image()?))
        })??;
        data["scene"] = h.update(cx, |a, _, cx| {
            json!(
                a.dialogs_host
                    .read(cx)
                    .model
                    .onboarding
                    .as_ref()
                    .map(|v| v.flow.scene)
            )
        })?;
        img.save(out.join(format!("wizard-primary-{k}.png")))?;
        states.insert(k.into(), data);
    }
    fs::write(
        out.join("wizard-primary.json"),
        serde_json::to_vec_pretty(&states)?,
    )?;
    anyhow::ensure!(
        states["sweep"]["sweep"]
            .as_f64()
            .is_some_and(|v| v > 0. && v < 1.)
            && states["hover"]["y"] == -2.
            && states["hover"]["arrow"] == 3.,
        "missing hover sweep or lift"
    );
    anyhow::ensure!(
        states["pressed"]["scale"]
            .as_f64()
            .is_some_and(|v| v < 0.99)
            && states["pressed"]["alpha"]
                .as_f64()
                .is_some_and(|v| (v - 0.8).abs() < 0.01)
            && states["cancel"]["scene"] == states["rest"]["scene"],
        "incorrect press/drag cancellation"
    );
    anyhow::ensure!(
        states["disabled"]["enabled"] == false
            && states["disabled"]["scene"] != states["cancel"]["scene"]
            && states["disabled"]["alpha"]
                .as_f64()
                .is_some_and(|v| (v - 0.4).abs() < 0.01),
        "first click did not advance and disable unselected step"
    );
    Ok(())
}
