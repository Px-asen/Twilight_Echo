//! Hidden production-window backup integration. File selection is injected; no desktop picker or relaunch.
use super::lyrics_settings_probe::{anchor, click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    out: &std::path::Path,
    name: &str,
) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
 fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&serde_json::json!({"hidden":true,"model":v.settings_domain.personal.model,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
async fn idle(h: WindowHandle<TwilightDesktopApp>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..100 {
        frame(h, cx).await?;
        if !h.update(cx, |v, _, _| v.settings_domain.personal.model.busy)? {
            let err = h.update(cx, |v, _, _| v.settings_domain.personal.model.error.clone())?;
            anyhow::ensure!(err.is_empty(), "{err}");
            return Ok(());
        }
    }
    anyhow::bail!("operation timed out")
}
async fn reveal(
    h: WindowHandle<TwilightDesktopApp>,
    id: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..7 {
        let inside = h.update(cx, |_, w, cx| -> anyhow::Result<bool> {
            hidden(w)?;
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .ok_or_else(|| anyhow::anyhow!("no control {id}"))?;
            let height = w.viewport_size().height.as_f32();
            let y = b[1] + b[3] / 2.;
            if y > height * 0.11 && y < height * 0.89 {
                return Ok(true);
            }
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(795.), px(height * 0.5)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if y >= height * 0.89 { -250. } else { 250. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if inside {
            return Ok(());
        }
        frame(h, cx).await?;
    }
    anyhow::bail!("{id} could not be scrolled into preview")
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("personal-backup-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move|cx|{
 gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).expect("fonts");cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(twilight_ui::audit::NativeUiAudit::default());
 cx.spawn(async move|cx|{let job=async{
 let config=||twilight_core::TwilightRuntimeConfig::isolated(profile.clone(),None);let rt=TwilightRuntime::new(config())?;
 rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.online_lyrics_fallback=false;s.smtc_enabled=false;})?;
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));
 cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.refresh_settings_projection();v.set_active_tool(Some(TitleBarTool::Settings),cx);v.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::System;v}))})?;
 frame(h,cx).await?;anchor(h,"personal-backup",cx).await?;snap(h,cx,&out,"panel")?;
 click(h,"backup-provenance",cx)?;frame(h,cx).await?;click(h,"backup-provenance-load",cx)?;idle(h,cx).await?;snap(h,cx,&out,"legacy")?;click(h,"backup-provenance",cx)?;frame(h,cx).await?;
 click(h,"backup-export-options",cx)?;frame(h,cx).await?;snap(h,cx,&out,"options")?;
 click(h,"backup-export-radio",cx)?;frame(h,cx).await?;anyhow::ensure!(!h.update(cx,|v,_,_|v.settings_domain.personal.model.export.contains(&"radio".into()))?);
 let exp=profile.join("native-export.json");h.update(cx,|v,_,cx|v.backup_file(true,exp.clone(),cx))?;idle(h,cx).await?;
 let exported=twilight_core::personal_backup::read_json(&exp,twilight_core::personal_backup::LIMIT)?;anyhow::ensure!(exported["version"]==2&&exported["data"].get("radio").is_none());
 click(h,"backup-export-options",cx)?;frame(h,cx).await?;
 let fixture=profile.join("source-v2.json");fs::write(&fixture,include_str!("../../twilight-db/tests/fixtures/personal/electron-v2.json"))?;
 h.update(cx,|v,_,cx|v.backup_file(false,fixture.clone(),cx))?;idle(h,cx).await?;snap(h,cx,&out,"preview")?;
 click(h,"backup-policy-trigger",cx)?;frame(h,cx).await?;click(h,"backup-policy-opt-1",cx)?;frame(h,cx).await?;reveal(h,"backup-refresh",cx).await?;snap(h,cx,&out,"dirty")?;
 click(h,"backup-refresh",cx)?;idle(h,cx).await?;anyhow::ensure!(h.update(cx,|v,_,_|v.settings_domain.personal.model.options==v.settings_domain.personal.model.confirmed)?);
 reveal(h,"backup-cancel",cx).await?;click(h,"backup-cancel",cx)?;frame(h,cx).await?;anyhow::ensure!(!twilight_core::personal_backup::has_pending(rt.app().paths().data_dir.as_path()));
 h.update(cx,|v,_,cx|v.backup_file(false,fixture.clone(),cx))?;idle(h,cx).await?;reveal(h,"backup-stage",cx).await?;click(h,"backup-stage",cx)?;idle(h,cx).await?;snap(h,cx,&out,"staged")?;
 anyhow::ensure!(twilight_core::personal_backup::has_pending(&rt.app().paths().data_dir)&&twilight_core::twilight_db::library::get_track_by_id(rt.app().db(),"fixture-song")?.is_none());
 h.update(cx,|_,w,_|w.remove_window())?;drop(rt);let reopened=TwilightRuntime::new(config())?;
 let actual=twilight_core::twilight_db::library::get_track_by_id(reopened.app().db(),"fixture-song")?.ok_or_else(||anyhow::anyhow!("production restart did not restore track"))?;
 anyhow::ensure!(actual.rating_steps==Some(7));let dst=profile.join("reopened.json");let owners=twilight_core::personal_backup::Service::new(&reopened.app().paths().data_dir,reopened.app().db().clone());owners.export(&dst,&["music".into(),"library".into()])?;
 fs::write(out.join("result.json"),serde_json::to_vec_pretty(&serde_json::json!({"passed":true,"hidden":true,"activeProfile":profile,"export":exp,"restart":dst,"track":actual,"windowsRelaunched":false}))?)?;
 Ok::<_,anyhow::Error>(())}.await;*finished.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe incomplete"))?
}
