//! Recapture only raw fields, declared controls and copy feedback changed after R3.
use super::*;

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
        raw_fields(h, rt, out, states, cx).await?;

        // Resume the already-accepted R3 token state before the declared-control
        // sequence. The unchanged preset/filter/gradient gestures are not rerun.
        let mut p = project(h, cx)?;
        for (key, value) in [
            ("motion.soft", "linear"),
            (
                "playback.backdrop.filter",
                "blur(12px) saturate(1.22) brightness(0.52)",
            ),
            (
                "playback.progress.fill",
                "linear-gradient(45deg, #123456, #0d9488)",
            ),
            ("material.surfaceOpacity", "57%"),
        ] {
            p.tokens.pure_white.insert(key.into(), value.into());
        }
        event(h, Event::WorkshopReplaceProject(Box::new(p)), cx).await?;
        declared(h, rt, out, states, cx).await?;
        event(h, Event::WorkshopSaveNow, cx).await?;
        stable(h, cx).await?;
        verify_notice(h, "", cx)?;
        checks["copyNoticePersistedThroughAutosaveAndReset"] = json!(true);
        checks["explicitSaveClearsNotice"] = json!(true);
        checks["rawFieldsAndDeclaredSpacing"] = json!(true);
        Ok(())
    })
}

fn raw_fields<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        search(h, "navigation.shadow", cx).await?;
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
        Ok(())
    })
}
