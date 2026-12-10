//! Real installed-source snapshots and project persistence, paired with original15.
use super::*;
use serde_json::Value;
const FIXTURE: &str = include_str!("../../../scripts/fixtures/gpui-workshop-palette-base.json");
const PLUGIN: &str = "com.twilightecho.theme.base-contract";

pub(super) fn group_return<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<Value>,
    checks: &'a mut Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        part(h, AppearancePartId::Navigation, cx).await?;
        more(h, cx).await?;
        choose(h, "appearance-workshop-context-group", 14, cx).await?;
        super::super::snapshot(h, rt, out, "professional-css-entered", states, cx).await?;
        let context = h.update(cx, |a, _, _| {
            a.shared.lock().unwrap().appearance_workspace.workshop_tool
                == Some(WorkshopTool::Context)
        })?;
        if context {
            choose(h, "appearance-workshop-context-group", 1, cx).await?;
        } else {
            choose(h, "appearance-workspace-ws-tool-group", 10, cx).await?;
        }
        super::super::snapshot(h, rt, out, "professional-return-to-color", states, cx).await?;
        let after=h.update(cx,|a,_,cx|{
            let g=a.shared.lock().unwrap();let m=&g.appearance_workspace;
            json!({"tool":format!("{:?}",m.workshop_tool),"group":m.workshop.active_simple_group,"contextPresent":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("appearance-workshop-context-group-trigger")})
        })?;
        checks["professionalReturn"] = json!({"contextRetainedOnEntry":context,"returned":after,"matchesSource":context&&after["contextPresent"]==true&&after["group"]=="配色"});
        Ok(())
    })
}

fn select_group<'a>(h: H, index: usize, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move { choose(h, "appearance-workshop-context-group", index, cx).await })
}

fn reopen(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(async move {
        if h.update(cx, |a, _, _| {
            a.shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop_tool
                .is_some()
        })? {
            press(h, "appearance-workspace-ws-close", cx).await?;
        }
        more(h, cx).await
    })
}

fn wait_base(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(async move {
        for _ in 0..200 {
            frame(h, cx).await?;
            if h.update(cx, |a, _, _| {
                !a.shared
                    .lock()
                    .unwrap()
                    .appearance_workspace
                    .workshop
                    .checking_base
            })? {
                stable(h, cx).await?;
                return Ok(());
            }
        }
        anyhow::bail!("base snapshot did not complete")
    })
}

fn package(out: &Path, f: &Value) -> anyhow::Result<PathBuf> {
    let dir = out.join("source-plugin");
    fs::create_dir_all(&dir)?;
    let css = f["project"]["base"]["css"]
        .as_str()
        .unwrap()
        .replace("#e5edf5", "#d8ece2")
        + "\n:root{--base-contract-image:url(\"base.png\")}";
    fs::write(dir.join("theme.css"), css)?;
    let (_, image) = twilight_ui::decode_data_uri_asset(super::super::IMAGE)
        .ok_or_else(|| anyhow::anyhow!("invalid base source fixture image"))?;
    fs::write(dir.join("base.png"), image)?;
    fs::write(
        dir.join("LICENSE"),
        "Apache License, Version 2.0 — fixture notice",
    )?;
    let manifest = json!({"id":PLUGIN,"name":"来源更新验收","version":"1.1.0","description":"Isolated Workshop source update fixture","author":"更新作者","license":"Apache-2.0","type":["theme"],"apiVersion":3,"engines":{"twilightEcho":">=0.20.0"},"permissions":[],"contributes":{"themes":[{"id":"base","name":"来源更新验收","stylesheet":"theme.css","structured":f["project"]["base"]["structured"],"variables":{"--te-base-contract":"updated"},"editor":f["candidate"]["editor"]}]}});
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(dir)
}
fn install<'a>(rt: &'a TwilightRuntime, path: &'a Path, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    let manager = rt.plugin_manager().clone();
    let path = path.to_path_buf();
    Box::pin(async move {
        cx.update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                manager.install_dev_directory(&path, true).await
            })
        })
        .await??;
        Ok(())
    })
}
fn capture<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    name: &'a str,
    fixture: &'a Value,
    states: &'a mut Vec<Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        stable(h, cx).await?;
        let stored = save(h, rt, cx).await?;
        if name.starts_with("base-") {
            let candidate = h.update(cx, |a, _, _| {
                a.shared
                    .lock()
                    .unwrap()
                    .appearance_workspace
                    .workshop
                    .candidate
                    .is_some()
            })?;
            show(
                h,
                if candidate {
                    "appearance-workshop-base-cancel"
                } else {
                    "appearance-workshop-base-check"
                },
                cx,
            )
            .await?;
        } else {
            show(h, "appearance-workspace-ws-close", cx).await?;
        }
        let expected = fixture["states"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap();
        let saved = serde_json::to_value(&stored)?;
        for key in ["tokens", "values", "description"] {
            anyhow::ensure!(
                saved[key] == expected[key],
                "{name}: {key} differs from original"
            );
        }
        anyhow::ensure!(
            saved["base"]["version"] == expected["baseVersion"]
                && saved["base"]["license"] == expected["license"],
            "{name}: stored base differs from original"
        );
        let original: WorkshopProject = serde_json::from_value(fixture["project"].clone())?;
        anyhow::ensure!(
            stored.editor == original.editor,
            "{name}: personal declarations changed"
        );
        let mut expected_preview: twilight_theme::WorkshopBase = serde_json::from_value(
            if expected["candidate"] == true || expected["baseVersion"] == "1.1.0" {
                fixture["candidate"].clone()
            } else {
                fixture["project"]["base"].clone()
            },
        )?;
        let mut actual_preview = h.update(cx, |a, _, _| {
            a.shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .preview_project()
                .base
        })?;
        // Digests describe each runtime's serialization; compare all source content directly.
        expected_preview.digest = None;
        actual_preview.digest = None;
        anyhow::ensure!(
            actual_preview == expected_preview,
            "{name}: source preview snapshot differs from original"
        );
        let observation=h.update(cx,|a,w,cx|{
            let g=a.shared.lock().unwrap();let m=&g.appearance_workspace;
            let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let palette:Vec<_>=audit.elements.keys().filter(|k|k.starts_with("appearance-workshop-palette-")).cloned().collect();
            anyhow::ensure!(m.workshop.candidate.is_some()==expected["candidate"].as_bool().unwrap(),"{name}: candidate state differs");
            anyhow::ensure!(palette.len()==expected["palette"].as_array().unwrap().len(),"{name}: palette visibility differs");
            if m.workshop.candidate.is_some(){anyhow::ensure!(!m.workshop.can_finish()&&!m.workshop_live_preview,"candidate permits finishing");}
            Ok::<_,anyhow::Error>(json!({"name":name,"hidden":true,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"candidate":m.workshop.candidate,"canFinish":m.workshop.can_finish(),"error":m.source_error,"stored":stored,"previewBase":m.workshop.preview_project().base,"palette":palette,"marks":audit.elements.iter().filter(|(k,_)|k.starts_with("appearance-")).collect::<std::collections::BTreeMap<_,_>>()}))
        })??;
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.draw(cx).clear(cx);
            let rendered = w.render_to_image()?;
            rendered.save(out.join(format!("{name}.png")))?;
            if name.starts_with("palette-dark") {
                let outside=rendered.get_pixel(200,400).0;
                anyhow::ensure!(outside[0]>=235&&outside[1]>=235&&outside[2]>=235,"dark source mask escaped into editor canvas: {outside:?}");
            }
            if name != "base-initial" {
                let expected =
                    if expected["candidate"] == true || expected["baseVersion"] == "1.1.0" {
                        [216u8, 236, 226]
                    } else {
                        [229, 237, 245]
                    };
                let pixel = rendered.get_pixel(620, 400).0;
                anyhow::ensure!(
                    (0..3).all(|channel| (i16::from(pixel[channel])
                        - i16::from(expected[channel]))
                    .abs()
                        <= 2),
                    "{name}: actual sidebar pixels {pixel:?} did not update to {expected:?}"
                );
            }
            Ok::<_, anyhow::Error>(())
        })??;
        fs::write(
            out.join(format!("{name}.json")),
            serde_json::to_vec_pretty(&observation)?,
        )?;
        states.push(observation);
        Ok(())
    })
}

pub(super) fn run<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<Value>,
    checks: &'a mut Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(async move {
        let fixture: Value = serde_json::from_str(FIXTURE)?;
        let source = package(out, &fixture)?;
        install(rt, &source, cx).await?;
        let p: WorkshopProject = serde_json::from_value(fixture["project"].clone())?;
        event(h, Event::WorkshopImported(Ok(p)), cx).await?;
        event(h, Event::WorkshopTool(Some(WorkshopTool::Project)), cx).await?;
        capture(h, rt, out, "base-initial", &fixture, states, cx).await?;
        press(h, "appearance-workspace-ws-close", cx).await?;
        part(h, AppearancePartId::Navigation, cx).await?;
        more(h, cx).await?;
        select_group(h, 1, cx).await?;
        capture(h, rt, out, "palette-light", &fixture, states, cx).await?;
        press(h, "appearance-workshop-palette-violet", cx).await?;
        capture(h, rt, out, "palette-light-applied", &fixture, states, cx).await?;
        click(h, "appearance-undo", cx)?;
        stable(h, cx).await?;
        reopen(h, cx).await?;
        select_group(h, 1, cx).await?;
        capture(h, rt, out, "palette-light-undo", &fixture, states, cx).await?;
        click(h, "appearance-redo", cx)?;
        stable(h, cx).await?;
        reopen(h, cx).await?;
        select_group(h, 1, cx).await?;
        search(h, "primary", cx).await?;
        capture(h, rt, out, "palette-search-hidden", &fixture, states, cx).await?;
        search(h, "", cx).await?;
        press(h, "appearance-workspace-ws-close", cx).await?;
        super::super::super::super::action(h, AppEvent::AppearanceTone(ThemeTone::Dark), cx)
            .await?;
        more(h, cx).await?;
        select_group(h, 1, cx).await?;
        capture(h, rt, out, "palette-dark", &fixture, states, cx).await?;
        press(h, "appearance-workshop-palette-coral", cx).await?;
        capture(h, rt, out, "palette-dark-applied", &fixture, states, cx).await?;
        press(h, "appearance-workspace-ws-close", cx).await?;
        super::super::super::super::action(h, AppEvent::AppearanceTone(ThemeTone::PureWhite), cx)
            .await?;
        more(h, cx).await?;
        select_group(h, 0, cx).await?;
        field(
            h,
            "appearance-workspace-ws-meta-desc",
            "检查更新前保存的个人说明",
            false,
            cx,
        )
        .await?;
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        capture(h, rt, out, "base-candidate-cancel", &fixture, states, cx).await?;
        let revision = project(h, cx)?.revision;
        press(h, "appearance-workshop-base-cancel", cx).await?;
        capture(h, rt, out, "base-cancelled", &fixture, states, cx).await?;
        anyhow::ensure!(
            project(h, cx)?.revision == revision,
            "cancelling candidate changed revision"
        );
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        capture(h, rt, out, "base-candidate-adopt", &fixture, states, cx).await?;
        press(h, "appearance-workshop-base-adopt", cx).await?;
        capture(h, rt, out, "base-adopted", &fixture, states, cx).await?;
        click(h, "appearance-undo", cx)?;
        stable(h, cx).await?;
        reopen(h, cx).await?;
        select_group(h, 0, cx).await?;
        capture(h, rt, out, "base-adopt-undo", &fixture, states, cx).await?;
        click(h, "appearance-redo", cx)?;
        stable(h, cx).await?;
        reopen(h, cx).await?;
        select_group(h, 0, cx).await?;
        capture(h, rt, out, "base-adopt-redo", &fixture, states, cx).await?;
        let service = rt.plugin_manager().clone();
        cx.update(|cx| {
            gpui_tokio::Tokio::spawn(
                cx,
                async move { service.uninstall_plugin(PLUGIN, false).await },
            )
        })
        .await??;
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        capture(h, rt, out, "base-source-missing", &fixture, states, cx).await?;
        anyhow::ensure!(states.last().unwrap()["error"] == "来源主题插件已卸载");
        install(rt, &source, cx).await?;
        let service = rt.plugin_manager().clone();
        cx.update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                service.set_plugin_enabled(PLUGIN, false).await
            })
        })
        .await??;
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        capture(h, rt, out, "base-source-disabled", &fixture, states, cx).await?;
        anyhow::ensure!(states.last().unwrap()["error"] == "请先启用来源主题插件");
        checks["sourceStateCount"] = json!(15);
        checks["originalStateAndDiskEquality"] = json!(true);
        checks["actualInstalledPluginSnapshot"] = json!(true);
        checks["candidateCancelPreservesRevision"] = json!(true);
        checks["personalParametersPreserved"] = json!(true);
        // A failed source check does not make the ordinary editable project unsaveable.
        field(
            h,
            "appearance-workspace-ws-meta-desc",
            "更新失败后仍可保存个人修改",
            false,
            cx,
        )
        .await?;
        let saved = save(h, rt, cx).await?;
        anyhow::ensure!(
            saved.description == "更新失败后仍可保存个人修改"
                && saved.base.version.as_deref() == Some("1.1.0")
        );
        checks["saveAfterFailedUpdate"] = json!(true);
        field(h, "appearance-workspace-ws-meta-ver", "1.0", false, cx).await?;
        event(h, Event::WorkshopSaveNow, cx).await?;
        event(h, Event::WorkshopToggleLivePreview(true), cx).await?;
        event(h, Event::WorkshopExportTep, cx).await?;
        anyhow::ensure!(
            h.update(cx, |a, _, _| {
                let g = a.shared.lock().unwrap();
                let m = &g.appearance_workspace;
                !m.workshop_live_preview
                    && !m.workshop.can_finish()
                    && m.workshop.project.version == "1.0.0"
                    && m.workshop.invalid_meta.get("version").map(String::as_str) == Some("1.0")
            })?,
            "invalid input escaped its buffer or allowed finishing"
        );
        field(h, "appearance-workspace-ws-meta-ver", "1.0.0", false, cx).await?;
        save(h, rt, cx).await?;
        let service = rt.plugin_manager().clone();
        cx.update(|cx| {
            gpui_tokio::Tokio::spawn(
                cx,
                async move { service.set_plugin_enabled(PLUGIN, true).await },
            )
        })
        .await??;
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        anyhow::ensure!(
            h.update(cx, |a, _, _| a
                .shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .candidate
                .as_ref()
                .and_then(|b| b.version.as_deref())
                == Some("1.1.0"))?,
            "same-version source snapshot was rejected"
        );
        let original_id = project(h, cx)?.id;
        event(h, Event::WorkshopDuplicate, cx).await?;
        anyhow::ensure!(project(h, cx)?.id != original_id);
        event(h, Event::WorkshopTool(Some(WorkshopTool::Project)), cx).await?;
        press(h, "appearance-workshop-base-check", cx).await?;
        wait_base(h, cx).await?;
        anyhow::ensure!(h.update(cx, |a, _, _| {
            a.shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .candidate
                .is_some()
        })?);
        event(
            h,
            Event::SelectSource(format!("workshop:{original_id}")),
            cx,
        )
        .await?;
        anyhow::ensure!(
            h.update(cx, |a, _, _| {
                let g = a.shared.lock().unwrap();
                let ws = &g.appearance_workspace.workshop;
                ws.project.id == original_id
                    && ws.candidate.is_none()
                    && !ws.checking_base
                    && ws.invalid_meta.is_empty()
            })?,
            "saved-project switch retained a different project's candidate"
        );
        checks["metadataBufferAndFinishGuard"] = json!(true);
        checks["sameVersionCheckAndProjectSwitch"] = json!(true);
        Ok(())
    })
}
