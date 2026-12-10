//! Batch74: actual More controls, original strings and disk persistence in one native window.
use super::*;
#[path = "appearance_studio_parameter_extras_probe.rs"]
mod extras;
#[path = "appearance_studio_parameter_tail_probe.rs"]
mod tail;
#[path = "appearance_studio_palette_base_probe.rs"]
mod palette_base;
pub(super) fn run_palette_base<'a>(h:H,rt:&'a TwilightRuntime,out:&'a Path,states:&'a mut Vec<serde_json::Value>,checks:&'a mut serde_json::Value,cx:&'a mut AsyncApp)->ProbeFuture<'a>{palette_base::run(h,rt,out,states,checks,cx)}
pub(super) fn run_group_return<'a>(h:H,rt:&'a TwilightRuntime,out:&'a Path,states:&'a mut Vec<serde_json::Value>,checks:&'a mut serde_json::Value,cx:&'a mut AsyncApp)->ProbeFuture<'a>{palette_base::group_return(h,rt,out,states,checks,cx)}

pub(super) fn run_tail<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    tail::run(h, rt, out, states, checks, cx)
}

fn verify_notice(h: H, expected: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        let g = app.shared.lock().unwrap();
        anyhow::ensure!(g.appearance_workspace.workshop_notice == expected, "incorrect Workshop notice");
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        anyhow::ensure!(audit.values.get("workshop-context-notice").map(String::as_str) == Some(expected), "notice was not rendered");
        anyhow::ensure!(audit.elements.contains_key("appearance-workshop-context-notice") != expected.is_empty(), "notice visibility is incorrect");
        Ok(())
    })?
}

pub(super) fn run_extras<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    extras::run(h, rt, out, states, checks, cx)
}

fn snapshot<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    name: &'a str,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        show(h, "appearance-workspace-ws-close", cx).await?;
        super::snapshot(h, rt, out, name, states, cx).await
    })
}

fn choose<'a>(h: H, id: &'a str, index: usize, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        let trigger = format!("{id}-trigger");
        show(h, &trigger, cx).await?;
        click(h, &trigger, cx)?;
        frame(h, cx).await?;
        click(h, &format!("{id}-opt-{index}"), cx)?;
        stable(h, cx).await
    })
}

fn show<'a>(h: H, id: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        for _ in 0..16 {
            let r = canvas_probe::rect(h, id, cx)?;
            let p = canvas_probe::rect(h, "appearance-workshop-inspector", cx)?;
            if r[1] >= p[1] + 5. && r[1] + r[3] <= p[1] + p[3] - 5. {
                return Ok(());
            }
            let down = r[1] + r[3] > p[1] + p[3] - 5.;
            cx.update_window(h.into(), |_, w, cx| {
                hidden(w)?;
                w.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(px(p[0] + p[2] * 0.5), px(p[1] + p[3] * 0.5)),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(
                            px(0.),
                            px(if down { -130. } else { 130. }),
                        )),
                        ..Default::default()
                    }),
                    cx,
                );
                Ok::<_, anyhow::Error>(())
            })??;
            frame(h, cx).await?;
        }
        anyhow::bail!("parameter control is not visible: {id}")
    })
}
fn field<'a>(
    h: H,
    id: &'a str,
    value: &'a str,
    submit: bool,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        show(h, id, cx).await?;
        click(h, id, cx)?;
        key(h, "ctrl-a", cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let mut stroke = gpui::Keystroke::parse("x")?;
            stroke.key_char = Some(value.into());
            w.dispatch_keystroke(stroke, cx);
            Ok::<_, anyhow::Error>(())
        })??;
        if submit {
            key(h, "enter", cx)?;
        }
        stable(h, cx).await
    })
}
fn search<'a>(h: H, value: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        field(h, "appearance-workshop-context-search", value, false, cx).await?;
        anyhow::ensure!(
            h.update(cx, |_, _, cx| cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("workshop-context-search")
                .is_some_and(|v| v == value))?,
            "search did not take input {value}"
        );
        Ok(())
    })
}
fn press<'a>(h: H, id: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        show(h, id, cx).await?;
        click(h, id, cx)?;
        stable(h, cx).await
    })
}
fn range<'a>(h: H, id: &'a str, ratio: f32, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        show(h, id, cx).await?;
        let r = canvas_probe::rect(h, id, cx)?;
        let p = [r[0] + 19. + (r[2] - 38.) * ratio, r[1] + r[3] * 0.5];
        canvas_probe::input(h, "hover", p, cx)?;
        canvas_probe::input(h, "down", p, cx)?;
        frame(h, cx).await?;
        canvas_probe::input(h, "up", p, cx)?;
        stable(h, cx).await
    })
}
fn verify_token(h: H, key: &str, value: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let p = project(h, cx)?;
    anyhow::ensure!(
        p.tokens.pure_white.get(key).map(String::as_str) == value,
        "incorrect token {key}: {:?}, wanted {value:?}",
        p.tokens.pure_white.get(key)
    );
    Ok(())
}
fn verify_control(h: H, key: &str, value: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let p = project(h, cx)?;
    anyhow::ensure!(
        p.values.pure_white.get(key).map(String::as_str) == value,
        "incorrect declared value {key}: {:?}, wanted {value:?}",
        p.values.pure_white.get(key)
    );
    Ok(())
}

pub(super) fn run<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        let mut p = project(h, cx)?;
        p.name = "参数控件验收".into();
        p.editor = Some(serde_json::from_str(include_str!(
            "../../../scripts/fixtures/gpui-workshop-parameters.json"
        ))?);
        event(h, Event::WorkshopReplaceProject(Box::new(p)), cx).await?;
        part(h, AppearancePartId::Navigation, cx).await?;
        more(h, cx).await?;
        tokens(h, rt, out, states, cx).await?;
        declared(h, rt, out, states, cx).await?;
        gestures(h, cx).await?;
        checks["shadowResetToSource"] = json!(true);
        checks["tokenStringTypes"] = json!(true);
        checks["filteredResetIsolation"] = json!(true);
        checks["pointerKeyboardControls"] = json!(true);
        checks["sourceStateCount"] = json!(19);
        checks["numericDragSingleUndoAndCancel"] = json!(true);
        Ok(())
    })
}

fn gestures(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(async move {
        search(h, "sample-number", cx).await?;
        let id = "appearance-ws-context-control-sample-number-range";
        show(h, id, cx).await?;
        let r = canvas_probe::rect(h, id, cx)?;
        let point = |ratio: f32| [r[0] + 19. + (r[2] - 38.) * ratio, r[1] + r[3] * 0.5];
        let baseline = project(h, cx)?;
        canvas_probe::input(h, "down", point(0.3), cx)?;
        frame(h, cx).await?;
        for ratio in [0.4, 0.5, 0.6] {
            canvas_probe::input(h, "move", point(ratio), cx)?;
            frame(h, cx).await?;
        }
        canvas_probe::input(h, "up", point(0.6), cx)?;
        stable(h, cx).await?;
        verify_control(h, "sample-number", Some("30px"), cx)?;
        click(h, "appearance-undo", cx)?;
        stable(h, cx).await?;
        anyhow::ensure!(
            project(h, cx)?.values.pure_white.get("sample-number")
                == baseline.values.pure_white.get("sample-number"),
            "numeric drag created multiple undo checkpoints"
        );
        let r = canvas_probe::rect(h, id, cx)?;
        let point = |ratio: f32| [r[0] + 19. + (r[2] - 38.) * ratio, r[1] + r[3] * 0.5];
        canvas_probe::input(h, "down", point(0.3), cx)?;
        frame(h, cx).await?;
        canvas_probe::input(h, "move", point(0.8), cx)?;
        frame(h, cx).await?;
        key(h, "escape", cx)?;
        frame(h, cx).await?;
        canvas_probe::input(h, "up", point(0.8), cx)?;
        stable(h, cx).await?;
        anyhow::ensure!(
            project(h, cx)?.values.pure_white.get("sample-number")
                == baseline.values.pure_white.get("sample-number"),
            "cancelled numeric drag changed the value"
        );
        Ok(())
    })
}

fn tokens<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        search(h, "navigation.shadow", cx).await?;
        snapshot(h, rt, out, "shadow-source", states, cx).await?;
        press(
            h,
            "appearance-ws-context-token-navigation.shadow-choice-2",
            cx,
        )
        .await?;
        verify_token(
            h,
            "navigation.shadow",
            Some("0 10px 28px rgba(0, 0, 0, 0.2)"),
            cx,
        )?;
        snapshot(h, rt, out, "shadow-preset", states, cx).await?;
        press(h, "appearance-ws-context-token-navigation.shadow-raw", cx).await?;
        field(
            h,
            "appearance-ws-context-token-navigation.shadow-value",
            "1px 2px 3px rgba(1, 2, 3, 0.4)",
            true,
            cx,
        )
        .await?;
        verify_token(
            h,
            "navigation.shadow",
            Some("1px 2px 3px rgba(1, 2, 3, 0.4)"),
            cx,
        )?;
        snapshot(h, rt, out, "shadow-raw", states, cx).await?;
        press(h, "appearance-ws-context-token-navigation.shadow-reset", cx).await?;
        verify_token(h, "navigation.shadow", None, cx)?;
        snapshot(h, rt, out, "shadow-reset", states, cx).await?;
        search(h, "motion.soft", cx).await?;
        press(h, "appearance-ws-context-token-motion.soft-choice-0", cx).await?;
        verify_token(h, "motion.soft", Some("linear"), cx)?;
        snapshot(h, rt, out, "easing-preset", states, cx).await?;
        search(h, "playback.backdrop.filter", cx).await?;
        range(
            h,
            "appearance-ws-context-token-playback.backdrop.filter-blur",
            0.12,
            cx,
        )
        .await?;
        verify_token(
            h,
            "playback.backdrop.filter",
            Some("blur(12px) saturate(1.22) brightness(0.52)"),
            cx,
        )?;
        snapshot(h, rt, out, "filter-blur", states, cx).await?;
        search(h, "playback.progress.fill", cx).await?;
        range(
            h,
            "appearance-ws-context-token-playback.progress.fill-angle",
            0.125,
            cx,
        )
        .await?;
        verify_token(
            h,
            "playback.progress.fill",
            Some("linear-gradient(45deg, #2563eb, #0d9488)"),
            cx,
        )?;
        show(h, "appearance-workshop-context-search", cx).await?;
        snapshot(h, rt, out, "gradient-angle", states, cx).await?;
        let p = project(h, cx)?;
        event(
            h,
            Event::WorkshopColorPicked(
                p.id,
                ThemeTone::PureWhite,
                "gradient:0:playback.progress.fill".into(),
                "#2563eb".into(),
                Ok(Some("#123456".into())),
            ),
            cx,
        )
        .await?;
        verify_token(
            h,
            "playback.progress.fill",
            Some("linear-gradient(45deg, #123456, #0d9488)"),
            cx,
        )?;
        snapshot(h, rt, out, "gradient-color", states, cx).await?;
        search(h, "material.surfaceOpacity", cx).await?;
        range(
            h,
            "appearance-ws-context-token-material.surfaceOpacity-range",
            17. / 60.,
            cx,
        )
        .await?;
        verify_token(h, "material.surfaceOpacity", Some("57%"), cx)?;
        snapshot(h, rt, out, "numeric-token", states, cx).await?;
        Ok(())
    })
}

fn declared<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        search(h, "sample-number", cx).await?;
        snapshot(h, rt, out, "declared-number-source", states, cx).await?;
        field(
            h,
            "appearance-ws-context-control-sample-number-value",
            "23.5",
            false,
            cx,
        )
        .await?;
        verify_control(h, "sample-number", Some("23.5px"), cx)?;
        snapshot(h, rt, out, "declared-number", states, cx).await?;
        press(h, "appearance-ws-context-control-sample-number-reset", cx).await?;
        verify_control(h, "sample-number", None, cx)?;
        snapshot(h, rt, out, "declared-number-reset", states, cx).await?;
        search(h, "sample-flag", cx).await?;
        press(h, "appearance-ws-context-control-sample-flag", cx).await?;
        verify_control(h, "sample-flag", Some("on"), cx)?;
        snapshot(h, rt, out, "declared-boolean", states, cx).await?;
        search(h, "sample-select", cx).await?;
        choose(h, "appearance-ws-context-control-sample-select", 2, cx).await?;
        verify_control(h, "sample-select", Some("strong"), cx)?;
        snapshot(h, rt, out, "declared-select", states, cx).await?;
        search(h, "sample-text", cx).await?;
        field(
            h,
            "appearance-ws-context-control-sample-text",
            "保留文字",
            false,
            cx,
        )
        .await?;
        verify_control(h, "sample-text", Some("保留文字"), cx)?;
        snapshot(h, rt, out, "declared-text", states, cx).await?;
        search(h, "sample-color", cx).await?;
        press(h, "appearance-ws-context-control-sample-color-raw", cx).await?;
        field(
            h,
            "appearance-ws-context-control-sample-color-value",
            "rgba(35, 69, 103, 0.42)",
            false,
            cx,
        )
        .await?;
        verify_control(h, "sample-color", Some("rgba(35, 69, 103, 0.42)"), cx)?;
        snapshot(h, rt, out, "declared-color-raw", states, cx).await?;
        press(h, "appearance-ws-context-control-sample-color-reset", cx).await?;
        verify_control(h, "sample-color", None, cx)?;
        snapshot(h, rt, out, "declared-color-reset", states, cx).await?;
        search(h, "sample-select", cx).await?;
        press(h, "appearance-workshop-context-copy", cx).await?;
        anyhow::ensure!(
            project(h, cx)?
                .values
                .dark
                .get("sample-select")
                .map(String::as_str)
                == Some("strong"),
            "filtered tone copy failed"
        );
        snapshot(h, rt, out, "filtered-copy", states, cx).await?;
        verify_notice(h, "已将当前分组从浅色复制到深色，可撤销", cx)?;
        press(h, "appearance-workshop-context-reset", cx).await?;
        verify_control(h, "sample-select", None, cx)?;
        verify_control(h, "sample-flag", Some("on"), cx)?;
        snapshot(h, rt, out, "filtered-reset", states, cx).await?;
        verify_notice(h, "已将当前分组从浅色复制到深色，可撤销", cx)?;
        Ok(())
    })
}
