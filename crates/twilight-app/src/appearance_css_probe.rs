//! Compiled CSS acceptance on the real application shell and Settings renderers.
use super::*;
use appearance_controller::Event;
use gpui::{MouseMoveEvent, PlatformInput, point};
use twilight_theme::native_style::{Color, Length};
use twilight_theme::{ThemeTone, WorkshopProject};

const CSS: &str = r#"
:root { --forward:var(--later);--later:#123456;--te-app-bg:var(--forward);--local-ink:#e4edf7; }
.app-shell {background:var(--forward)}
.settings-preview-page #general {--panel:#2c5044;background:var(--panel);border:3px solid #92bd76;border-radius:17px;padding:20px}
.settings-preview-page #general select {background:#263b55;color:var(--local-ink);border:2px solid #6688aa;border-radius:7px;padding:9px}
.settings-preview-page #general .soft-button {background:#445566;color:white;border:2px solid #abcdef;border-radius:13px}
.settings-preview-page #general .soft-button:hover {background:#7152a3}
.settings-preview-page .settings-section {background:#2c5044;border:3px solid #92bd76;border-radius:17px;padding:20px}
.settings-section button {background:#445566;color:white;border:2px solid #abcdef;border-radius:13px}
.settings-section button:disabled {opacity:.35}
.settings-section button:not(:disabled):hover {background:#7152a3}
.settings-section input {background:#263b55;color:var(--local-ink);border:2px solid #6688aa;border-radius:7px;padding:9px}
"#;

// Exact important override captured by the original mounted SettingsPage.
const IMPORTANT_CSS: &str = ".settings-preview-page #general select{background:#263b55!important;color:#e4edf7!important;padding:9px!important;border-radius:7px!important}";

fn runtime_evidence(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, window, cx| {
        let shared = app.shared.lock().unwrap();
        let model = &shared.appearance_workspace;
        let runtime = model.workshop.preview_runtime.as_ref()
            .ok_or_else(|| anyhow::anyhow!("no compiled Workshop runtime"))?;
        let global = cx.global::<ActiveThemeState>();
        let current = ActiveThemeState::for_window(window, cx).unwrap();
        let root = runtime.native_stylesheet.root_style(model.tone, &global.runtime.css_variables, &global.runtime.data_attributes);
        fs::write(out.join(format!("{name}-compiled.css")), &runtime.compiled.css)?;
        fs::write(out.join(format!("{name}-runtime.json")), serde_json::to_vec_pretty(&json!({
            "livePreview":model.workshop_live_preview,"error":model.source_error,
            "computedVariables":root.variables,"computedTokens":root.theme_tokens(),
            "windowVariables":current.runtime.css_variables,"windowTokens":current.runtime.tokens,
            "windowWorkshop":current.workshop_runtime.as_ref().map(|r|(&r.project_id,r.is_preview))
        }))?)?;
        Ok::<_,anyhow::Error>(())
    })?
}

fn pointer(h: H, target: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        let position = if let Some(id) = target {
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id)
                .and_then(|values| values.first()).ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
            point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else { point(px(12.), px(100.)) };
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {position, ..Default::default()}), cx);
        Ok::<_,anyhow::Error>(())
    })?
}

fn painted_pixels(out: &Path, name: &str, color: [u8;3]) -> anyhow::Result<usize> {
    Ok(image::open(out.join(format!("{name}.png")))?.to_rgba8().pixels()
        .filter(|pixel| pixel.0[..3] == color).count())
}

type ProbeFuture<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn dispatch(h: H, event: Event, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(event), cx))
}
fn frame(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(super::frame(h, cx))
}
fn settle(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(super::settle(h, cx))
}
fn reopen_project<'a>(h: H, id: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(async move {
        h.update(cx, |app, _, cx| app.set_active_tool(Some(TitleBarTool::Appearance), cx))?;
        settle(h, cx).await?;
        Box::pin(action(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx)).await?;
        anyhow::ensure!(h.update(cx, |app, _, _| {
            let shared = app.shared.lock().unwrap();
            shared.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop
                && shared.appearance_workspace.workshop.project.id == id
        })?, "saved project did not reopen in the Workshop");
        Ok(())
    })
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx| {
        let result=async {
            h.update(cx,|a,_,cx| {a.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());a.set_active_tool(Some(TitleBarTool::Settings),cx);a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;})?;
            let hwnd=h.update(cx,|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
            cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            frame(h,cx).await?;frame(h,cx).await?;
            shot(h,&out,"00-default-general",cx)?;
            h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            settle(h,cx).await?;
            action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
            let mut project:WorkshopProject=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            let id=project.id.clone();
            project.base.css=CSS.into();project.base.structured=None;project.base.editor=None;project.css=String::new();project.layers=None;project.base.variables.clear();
            project.tokens.dark.clear();project.tokens.pure_white.clear();
            dispatch(h,Event::WorkshopReplaceProject(Box::new(project.clone())),cx).await?;
            dispatch(h,Event::WorkshopSelectSurface(twilight_theme::WorkshopSurface::Settings),cx).await?;
            dispatch(h,Event::WorkshopTool(None),cx).await?;
            dispatch(h,Event::WorkshopCanvasEditing(false),cx).await?;
            shot(h,&out,"01-css-settings-preview",cx)?;
            runtime_evidence(h,&out,"01-css-preview",cx)?;
            pointer(h,Some("workshop-experience-button"),cx)?;
            frame(h,cx).await?;
            shot(h,&out,"01b-css-settings-hover",cx)?;
            let hover_pixels=painted_pixels(&out,"01b-css-settings-hover",[113,82,163])?;
            anyhow::ensure!(hover_pixels>20,"ordinary pointer motion did not paint the preview CSS hover: {hover_pixels}");
            pointer(h,None,cx)?;
            frame(h,cx).await?;
            shot(h,&out,"01c-css-settings-hover-exit",cx)?;
            anyhow::ensure!(painted_pixels(&out,"01c-css-settings-hover-exit",[113,82,163])?==0,"leaving preview retained CSS hover");
            let before=cx.update(|cx|cx.global::<ActiveThemeState>().runtime.tokens["surface.app"].clone());
            dispatch(h,Event::WorkshopToggleLivePreview(true),cx).await?;
            runtime_evidence(h,&out,"02-css-trial",cx)?;
            let trial=h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).unwrap().runtime.tokens["surface.app"].clone())?;
            anyhow::ensure!(trial=="#123456","forward variable not used in live trial: {trial}");
            shot(h,&out,"02-css-trial",cx)?;
            dispatch(h,Event::WorkshopToggleLivePreview(false),cx).await?;
            anyhow::ensure!(h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).unwrap().runtime.tokens["surface.app"]==before)?);
            h.update(cx,|a,_,cx| {a.set_active_tool(Some(TitleBarTool::Settings),cx);a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;})?;
            frame(h,cx).await?;frame(h,cx).await?;
            shot(h,&out,"02b-restored-general",cx)?;
            let original=image::open(out.join("00-default-general.png"))?.to_rgba8();
            let restored=image::open(out.join("02b-restored-general.png"))?.to_rgba8();
            anyhow::ensure!(original==restored,"unapplied CSS or trial restore changed the default settings screen");
            reopen_project(h,&id,cx).await?;
            dispatch(h,Event::WorkshopApply,cx).await?;
            let installed=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{id}.applied.json"));
            let persisted:WorkshopProject=serde_json::from_slice(&fs::read(&installed).map_err(|error|anyhow::anyhow!("read applied Workshop {}: {error}",installed.display()))?)?;
            anyhow::ensure!(persisted.base.css==CSS,"compiled authored CSS not persisted");
            h.update(cx,|a,_,cx| {
                a.set_active_tool(Some(TitleBarTool::Settings),cx);
                a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;
                cx.notify();
            })?;
            frame(h,cx).await?;frame(h,cx).await?;
            let actual=cx.update(|cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock().get("#general").cloned()).ok_or_else(||anyhow::anyhow!("real General settings did not compute native CSS"))?;
            anyhow::ensure!(actual.patch.background==Some(Color::Rgba([44,80,68,255])),"wrong actual card: {actual:?}");
            anyhow::ensure!(actual.patch.radii==[Some(Length::Px(17.));4] && actual.patch.padding==[Some(Length::Px(20.));4]);
            let select=cx.update(|cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock().get("select.preview-select").cloned()).ok_or_else(||anyhow::anyhow!("General select did not expose its original CSS class"))?;
            anyhow::ensure!(select.patch.background.is_none(),"normal authored select incorrectly beat original base specificity: {select:?}");
            shot(h,&out,"03-css-production-general",cx)?;
            let pixels=image::open(out.join("03-css-production-general.png"))?.to_rgba8();
            let painted=pixels.pixels().filter(|p|p.0[..3]==[44,80,68]).count();
            anyhow::ensure!(painted>20_000,"computed CSS did not paint the actual card: {painted}");
            pointer(h,Some("settings-target-reopen-onboarding"),cx)?;
            frame(h,cx).await?;
            shot(h,&out,"03b-css-production-hover",cx)?;
            let production_hover_pixels=painted_pixels(&out,"03b-css-production-hover",[113,82,163])?;
            anyhow::ensure!(production_hover_pixels>100,"actual General button did not paint CSS hover: {production_hover_pixels}");
            pointer(h,None,cx)?;
            frame(h,cx).await?;
            h.update(cx,|a,_,cx| {
                a.set_active_tool(None,cx);
                a.set_active_tool(Some(TitleBarTool::Settings),cx);
                a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;
                cx.notify();
            })?;
            frame(h,cx).await?;frame(h,cx).await?;
            shot(h,&out,"04-css-production-reopened",cx)?;
            let (_,active)=appearance_controller::load_workshop_projects(&rt.app().paths().data_dir);
            let reopened=active.ok_or_else(||anyhow::anyhow!("applied project did not reload"))?;
            let runtime=twilight_ui::theme_cx::WorkshopRuntimeState::from_project(&reopened,false).unwrap();
            let root=runtime.native_stylesheet.root_style(ThemeTone::PureWhite,&Default::default(),&Default::default());
            anyhow::ensure!(root.theme_tokens()["surface.app"]=="#123456");
            reopen_project(h,&id,cx).await?;
            project.css=IMPORTANT_CSS.into();
            dispatch(h,Event::WorkshopReplaceProject(Box::new(project)),cx).await?;
            dispatch(h,Event::WorkshopApply,cx).await?;
            h.update(cx,|a,_,cx| {
                a.set_active_tool(Some(TitleBarTool::Settings),cx);
                a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;
                cx.notify();
            })?;
            frame(h,cx).await?;frame(h,cx).await?;
            let important=cx.update(|cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock().get("select.preview-select").cloned()).ok_or_else(||anyhow::anyhow!("missing important select"))?;
            anyhow::ensure!(important.patch.background==Some(Color::Rgba([38,59,85,255])) && important.patch.padding==[Some(Length::Px(9.));4] && important.patch.radii==[Some(Length::Px(7.));4],"important controls failed: {important:?}");
            shot(h,&out,"05-css-important-controls",cx)?;
            let important_pixels=painted_pixels(&out,"05-css-important-controls",[38,59,85])?;
            anyhow::ensure!(important_pixels>1_000,"important controls computed without painting: {important_pixels}");
            reopen_project(h,&id,cx).await?;
            dispatch(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|a,_,cx| {
                a.set_active_tool(Some(TitleBarTool::Settings),cx);
                a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;
                cx.notify();
            })?;
            frame(h,cx).await?;frame(h,cx).await?;
            shot(h,&out,"06-css-uninstalled-general",cx)?;
            let uninstalled=image::open(out.join("06-css-uninstalled-general.png"))?.to_rgba8();
            anyhow::ensure!(original==uninstalled,"uninstalling CSS did not restore the default settings screen");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"project":id,"forwardVariable":trial,"trialRestored":before,"defaultRestoredPixelExact":true,"cardProperties":actual.properties,"selectProperties":select.properties,"paintedCardPixels":painted,"projectReloaded":true,"settingsReopened":true,"previewHoverPixels":hover_pixels,"previewHoverExit":true,"productionHoverPixels":production_hover_pixels,"importantProperties":important.properties,"importantPixels":important_pixels,"uninstalledPixelExact":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-css",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
