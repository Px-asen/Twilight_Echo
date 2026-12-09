//! Exercise the embedded terminal through the installed experience's real host requests.
use super::super::lyrics_settings_probe::click;
use super::*;

async fn panel(h: H, name: &str, tool: TitleBarTool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.native_rhine_action(
            A::Host {
                method: "host.panel".into(),
                params: json!({"name":name}),
                request: 0,
            },
            cx,
        )
    })?;
    settled(h, cx, |app, _| {
        app.shared.lock().is_ok_and(|s| s.active_tool == Some(tool))
    })
    .await
}

pub(super) async fn run(h: H, out: &std::path::Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let before = h.update(cx, |app, _, cx| {
        (
            app.runtime.as_ref().unwrap().app().playback().snapshot(),
            cx.global::<ActiveThemeState>().runtime.tokens.clone(),
        )
    })?;
    for (name, night) in [("day", false), ("night", true)] {
        click(
            h,
            if night {
                "rhine-tone-Night"
            } else {
                "rhine-tone-Day"
            },
            cx,
        )?;
        settled(h, cx, |app, cx| {
            app.rhine.view.as_ref().is_some_and(|v|
                (v.read(cx).preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night) == night)
        }).await?;
        panel(h, "settings", TitleBarTool::Settings, cx).await?;
        click(h, "settings-nav-general", cx)?;
        frame(h, cx).await?;
        for _ in 0..50 {
            key(h, "tab", cx)?;
            anyhow::ensure!(
                h.update(cx, |app, window, cx| {
                    use gpui::Focusable;
                    !app.rhine
                        .view
                        .as_ref()
                        .unwrap()
                        .read(cx)
                        .focus_handle(cx)
                        .contains_focused(window, cx)
                })?,
                "Tab entered the inert experience behind the terminal"
            );
        }
        click(h, "settings-nav-general", cx)?;
        frame(h, cx).await?;
        snap(h, &format!("host-console-{name}"), out, cx)?;
        click(h, "rhine-console-equalizer", cx)?;
        settled(h, cx, |app, _| {
            app.shared
                .lock()
                .is_ok_and(|s| s.dsp_workspace.active_tab == AudioWorkspaceTab::Equalizer)
        })
        .await?;
        snap(h, &format!("host-console-equalizer-{name}"), out, cx)?;
        if !night {
            click(h,"dsp-workspace-opra-search-toggle",cx)?;
            settled(h,cx,|a,_|a.shared.lock().is_ok_and(|s|s.dsp_workspace.opra_search_open)).await?;
            snap(h,"host-console-eq-headphone-search",out,cx)?;
            click(h,"dsp-workspace-opra-search-toggle",cx)?;
            settled(h,cx,|a,_|a.shared.lock().is_ok_and(|s|!s.dsp_workspace.opra_search_open)).await?;
        }
        click(h, "rhine-console-dsp", cx)?;
        settled(h, cx, |app, _| {
            app.shared
                .lock()
                .is_ok_and(|s| s.dsp_workspace.active_tab == AudioWorkspaceTab::DspRack)
        })
        .await?;
        snap(h, &format!("host-console-dsp-{name}"), out, cx)?;
        if !night {
            click(h,"rhine-rack-more",cx)?;
            settled(h,cx,|a,_|a.shared.lock().is_ok_and(|s|s.dsp_workspace.open_dropdown.as_deref()==Some("rack-more"))).await?;
            snap(h,"host-console-dsp-more",out,cx)?;
            click(h,"rhine-rack-reload",cx)?;
            settled(h,cx,|a,_|a.shared.lock().is_ok_and(|s|s.dsp_workspace.open_dropdown.is_none() && !s.dsp_workspace.dirty)).await?;
        }
        click(h, "rhine-console-plugins", cx)?;
        settled(h, cx, |app, _| {
            app.shared
                .lock()
                .is_ok_and(|s| s.active_tool == Some(TitleBarTool::Plugins))
        })
        .await?;
        snap(h, &format!("host-console-plugins-{name}"), out, cx)?;
        click(h, "rhine-console-close", cx)?;
        settled(h, cx, |app, _| !app.rhine.host_panel && app.rhine.active).await?;
        anyhow::ensure!(
            h.update(cx, |app, window, cx| {
                use gpui::Focusable;
                app.rhine
                    .view
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            })?,
            "closing terminal lost experience focus"
        );
    }
    panel(h, "equalizer", TitleBarTool::Dsp, cx).await?;
    anyhow::ensure!(h.update(
        cx,
        |app, _, _| app.shared.lock().unwrap().dsp_workspace.active_tab
            == AudioWorkspaceTab::Equalizer
    )?);
    key(h, "escape", cx)?;
    settled(h, cx, |app, _| !app.rhine.host_panel).await?;
    // The original embedded navigation changes at the actual 760px viewport.
    let hwnd = cx.update_window(h.into(), |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    resize_hidden(hwnd, 760, 820)?;
    cx.update_window(h.into(), |_, w, cx| w.bounds_changed(cx))?;
    frame(h, cx).await?;
    panel(h, "settings", TitleBarTool::Settings, cx).await?;
    snap(h, "host-console-compact-night", out, cx)?;
    for (index,id) in ["equalizer","dsp","plugins"].into_iter().enumerate() {
        click(h,&format!("rhine-console-{id}"),cx)?;
        settled(h,cx,|a,_|a.shared.lock().is_ok_and(|s|match index {
            0 => s.active_tool==Some(TitleBarTool::Dsp) && s.dsp_workspace.active_tab==AudioWorkspaceTab::Equalizer,
            1 => s.active_tool==Some(TitleBarTool::Dsp) && s.dsp_workspace.active_tab==AudioWorkspaceTab::DspRack,
            _ => s.active_tool==Some(TitleBarTool::Plugins),
        })).await?;
        snap(h,&format!("host-console-compact-{id}-night"),out,cx)?;
    }
    click(h, "rhine-console-close", cx)?;
    settled(h, cx, |app, _| !app.rhine.host_panel).await?;
    resize_hidden(hwnd, 1440, 960)?;
    cx.update_window(h.into(), |_, w, cx| w.bounds_changed(cx))?;
    frame(h, cx).await?;
    panel(h, "workshop", TitleBarTool::Appearance, cx).await?;
    h.update(cx, |app, _, cx| {
        app.handle_appearance_domain_event(
            appearance_controller::Event::SetToken(
                ThemeTone::Dark,
                "color.primary.500".into(),
                "#8547c2".into(),
            ),
            cx,
        )
    })?;
    frame(h, cx).await?;
    click(h, "rhine-console-equalizer", cx)?;
    settled(h, cx, |app, _| {
        app.shared
            .lock()
            .is_ok_and(|s| s.appearance_workspace.pending_leave)
    })
    .await?;
    snap(h, "host-console-dirty-guard", out, cx)?;
    h.update(cx, |app, _, cx| {
        app.handle_appearance_domain_event(appearance_controller::Event::ResolveLeave(false), cx)
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |app, _, _| app.shared.lock().is_ok_and(
        |s| s.active_tool == Some(TitleBarTool::Appearance) && s.appearance_workspace.dirty
    ))?);
    click(h, "rhine-console-equalizer", cx)?;
    settled(h, cx, |app, _| {
        app.shared
            .lock()
            .is_ok_and(|s| s.appearance_workspace.pending_leave)
    })
    .await?;
    h.update(cx, |app, _, cx| {
        app.handle_appearance_domain_event(appearance_controller::Event::ResolveLeave(true), cx)
    })?;
    settled(h, cx, |app, _| {
        app.shared.lock().is_ok_and(|s| {
            s.active_tool == Some(TitleBarTool::Dsp)
                && s.dsp_workspace.active_tab == AudioWorkspaceTab::Equalizer
        })
    })
    .await?;
    click(h, "rhine-console-close", cx)?;
    settled(h, cx, |app, _| !app.rhine.host_panel).await?;
    h.update(cx, |app, _, cx| -> anyhow::Result<()> {
        let after = app.runtime.as_ref().unwrap().app().playback().snapshot();
        anyhow::ensure!(
            after.window.as_ref().unwrap().queue == before.0.window.as_ref().unwrap().queue
        );
        anyhow::ensure!(
            after.clock.state == before.0.clock.state
                && (after.clock.position - before.0.clock.position).abs() < 0.01
        );
        anyhow::ensure!(
            cx.global::<ActiveThemeState>().runtime.tokens == before.1,
            "console or discarded draft changed global theme"
        );
        Ok(())
    })??;
    fs::write(
        out.join("console-receipt.json"),
        serde_json::to_vec_pretty(&json!({
            "realHostRequests":true,"settingsEqualizerDspPlugins":true,"bothTones":true,
            "workshopEntry":true,"dirtyCancelAndDiscard":true,"equalizerContinuationPreserved":true,
            "closeAndEscape":true,"sceneFocusRestored":true,"transportAndGlobalThemeUnchanged":true,
            "tabSkipsInertScene":true,"compactViewport":true,"compactPanels":true,
            "graphicHeadphoneSearch":true,"draftMenuReload":true
        }))?,
    )?;
    Ok(())
}
