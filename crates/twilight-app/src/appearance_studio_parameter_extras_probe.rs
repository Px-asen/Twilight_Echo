//! Remaining declared parameter paths, paired with the independent source extras run.
use super::*;
fn image_asset(id: &str) -> twilight_theme::WorkshopAsset {
    let mut asset = super::super::asset(id);
    if id == "parameter-imported" {
        asset.name = "导入的双色图片".into();
    }
    asset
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
        p.name = "参数补充验收".into();
        p.editor = Some(serde_json::from_str(include_str!(
            "../../../scripts/fixtures/gpui-workshop-parameter-extras.json"
        ))?);
        p.assets = Some(vec![image_asset("parameter-seeded")]);
        event(h, Event::WorkshopReplaceProject(Box::new(p)), cx).await?;
        part(h, AppearancePartId::Navigation, cx).await?;
        more(h, cx).await?;
        split(h, rt, out, states, cx).await?;
        images(h, rt, out, states, cx).await?;
        search(h, "sample-", cx).await?;
        press(h, "appearance-workshop-context-modified", cx).await?;
        press(h, "appearance-workshop-context-copy", cx).await?;
        let p = project(h, cx)?;
        anyhow::ensure!(
            p.values.dark.get("sample-target").map(String::as_str) == Some("23.5px")
                && !p.values.dark.contains_key("sample-other"),
            "modified-only copy touched unmodified control"
        );
        snapshot(h, rt, out, "modified-copy", states, cx).await?;
        verify_notice(h, "已将当前分组从浅色复制到深色，可撤销", cx)?;
        press(h, "appearance-workshop-context-reset", cx).await?;
        verify_control(h, "sample-target", None, cx)?;
        verify_control(h, "sample-other", None, cx)?;
        snapshot(h, rt, out, "modified-reset", states, cx).await?;
        verify_notice(h, "已将当前分组从浅色复制到深色，可撤销", cx)?;
        checks["splitBothTones"] = json!(true);
        checks["relinkFromSelectedTarget"] = json!(true);
        checks["imageBinding"] = json!(true);
        checks["modifiedScope"] = json!(true);
        Ok(())
    })
}
fn split<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        search(h, "sample-target", cx).await?;
        snapshot(h, rt, out, "split-linked", states, cx).await?;
        press(h, "appearance-ws-context-control-sample-target-link", cx).await?;
        let p = project(h, cx)?;
        anyhow::ensure!(
            p.unlinked.as_ref().and_then(|m| m.get("sample-target")) == Some(&true)
                && p.values
                    .pure_white
                    .get("sample-target.local")
                    .map(String::as_str)
                    == Some("10px")
                && p.values
                    .dark
                    .get("sample-target.streaming")
                    .map(String::as_str)
                    == Some("20px"),
            "unlink did not seed both targets and tones"
        );
        snapshot(h, rt, out, "split-unlinked", states, cx).await?;
        choose(h, "appearance-workshop-context-target", 1, cx).await?;
        field(
            h,
            "appearance-ws-context-control-sample-target-value",
            "23.5",
            false,
            cx,
        )
        .await?;
        verify_control(h, "sample-target.streaming", Some("23.5px"), cx)?;
        verify_control(h, "sample-target.local", Some("10px"), cx)?;
        snapshot(h, rt, out, "split-streaming", states, cx).await?;
        press(h, "appearance-workshop-context-copy", cx).await?;
        let p = project(h, cx)?;
        anyhow::ensure!(
            p.values
                .dark
                .get("sample-target.streaming")
                .map(String::as_str)
                == Some("23.5px")
                && p.values.dark.get("sample-target.local").map(String::as_str) == Some("20px"),
            "copy touched another target"
        );
        press(h, "appearance-ws-context-control-sample-target-link", cx).await?;
        let p = project(h, cx)?;
        anyhow::ensure!(
            !p.unlinked
                .as_ref()
                .is_some_and(|m| m.contains_key("sample-target"))
                && !p.values.pure_white.contains_key("sample-target.local")
                && !p.values.dark.contains_key("sample-target.streaming")
                && p.values.pure_white.get("sample-target").map(String::as_str) == Some("23.5px")
                && p.values.dark.get("sample-target").map(String::as_str) == Some("23.5px"),
            "relink lost selected target or retained obsolete keys"
        );
        snapshot(h, rt, out, "split-relinked", states, cx).await?;
        verify_notice(h, "已将当前分组从浅色复制到深色，可撤销", cx)?;
        Ok(())
    })
}
fn images<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        search(h, "sample-image", cx).await?;
        snapshot(h, rt, out, "image-source", states, cx).await?;
        choose(h, "appearance-ws-context-control-sample-image-asset", 1, cx).await?;
        let expected = format!("url('{}')", image_asset("parameter-seeded").data_url);
        verify_control(h, "sample-image", Some(&expected), cx)?;
        snapshot(h, rt, out, "image-selected", states, cx).await?;
        let p = project(h, cx)?;
        event(
            h,
            Event::WorkshopBoundAssetPicked(
                p.id,
                ThemeTone::PureWhite,
                "sample-image".into(),
                Ok(image_asset("parameter-imported")),
            ),
            cx,
        )
        .await?;
        verify_control(h, "sample-image", Some(&expected), cx)?;
        anyhow::ensure!(
            project(h, cx)?
                .assets
                .as_ref()
                .is_some_and(|assets| assets.iter().any(|a| a.id == "parameter-imported")),
            "image import did not preserve asset"
        );
        snapshot(h, rt, out, "image-imported", states, cx).await?;
        verify_notice(h, "", cx)?;
        press(h, "appearance-ws-context-control-sample-image-remove", cx).await?;
        verify_control(h, "sample-image", Some("none"), cx)?;
        snapshot(h, rt, out, "image-removed", states, cx).await?;
        press(h, "appearance-ws-context-control-sample-image-reset", cx).await?;
        verify_control(h, "sample-image", None, cx)?;
        snapshot(h, rt, out, "image-reset", states, cx).await?;
        Ok(())
    })
}
