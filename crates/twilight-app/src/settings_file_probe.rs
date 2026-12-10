//! Batch-only acceptance: real hidden GPUI controls, isolated settings/theme/SQLite files,
//! no OS picker, registry change, hardware engine, or app relaunch.
use super::lyrics_settings_probe::{anchor, click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use twilight_core::{
    settings::{PreviousButtonAction, SettingsResetGroup},
    twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks},
};
type H = WindowHandle<TwilightDesktopApp>;
async fn wait(h: H, cx: &mut AsyncApp) -> anyhow::Result<(String, String)> {
    for _ in 0..120 {
        frame(h, cx).await?;
        let (busy, ok, err) = h.update(cx, |v, _, _| {
            let g = v.shared.lock().unwrap();
            let s = &g.settings_workspace.system;
            (
                s.backup_busy,
                s.backup_notice.clone(),
                s.backup_error.clone(),
            )
        })?;
        if !busy {
            return Ok((ok, err));
        }
    }
    anyhow::bail!("settings action timed out")
}
fn shot(h: H, cx: &mut AsyncApp, out: &std::path::Path, k: &str) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{k}.png")))?;let sh=v.shared.lock().unwrap();let m=&sh.settings_workspace.system;fs::write(out.join(format!("native-{k}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"confirmation":v.settings_domain.file.pending.is_some(),"notice":m.backup_notice,"error":m.backup_error,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
/// An operation finishing is not the same as a confirmation button being painted. Wait for both
/// the production pending request *and* its current rendered control. Never click through a failed
/// selection, substitute a controller call, or mistake the previous import notice for success.
async fn confirmation(
    h: H,
    cx: &mut AsyncApp,
    stage: &str,
    out: &std::path::Path,
) -> anyhow::Result<()> {
    let mut last = Value::Null;
    for _ in 0..32 {
        frame(h, cx).await?;
        last=h.update(cx,|v,_,cx|{let s=v.shared.lock().unwrap();let m=&s.settings_workspace.system;let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
      json!({"picked":v.settings_domain.file.choice.is_none(),"pending":v.settings_domain.file.pending.is_some(),"button":audit.get("settings-file-confirm"),"busy":m.backup_busy,"error":m.backup_error,"notice":m.backup_notice,"fileButton":audit.get("settings-file-import")})
   })?;
        if last["picked"] == true
            && last["pending"] == true
            && last["button"].as_array().is_some_and(|b| !b.is_empty())
        {
            return Ok(());
        }
        if last["pending"] == false
            && last["busy"] == false
            && last["error"].as_str().is_some_and(|e| !e.is_empty())
        {
            break;
        }
    }
    shot(h, cx, out, "missing-confirmation")?;
    anyhow::bail!("{stage}: confirmation not presented: {last}")
}
async fn pick(
    h: H,
    cx: &mut AsyncApp,
    export: bool,
    p: PathBuf,
    out: &std::path::Path,
) -> anyhow::Result<(String, String)> {
    h.update(cx, |v, _, _| v.settings_domain.file.choice = Some(p))?;
    anchor(h, "settings-backup", cx).await?;
    click(
        h,
        if export {
            "settings-file-export"
        } else {
            "settings-file-import"
        },
        cx,
    )?;
    if !export {
        confirmation(h, cx, "file picker", out).await?
    }
    wait(h, cx).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("native-settings-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
 cx.spawn(async move|cx|{let result=async{
 let config=||twilight_core::TwilightRuntimeConfig::isolated(profile.clone(),None);let rt=TwilightRuntime::new(config())?;rt.choose_metadata_setup(false).await?;rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.smtc_enabled=false;s.online_lyrics_fallback=true;s.reset_group(SettingsResetGroup::Playback);s.previous_button_action=PreviousButtonAction::Previous;s.software_volume=0.28;s.light_accent_color="rose".into();})?;
 upsert_tracks(rt.app().db(),&[TrackInput{id:"persisted".into(),title:"Keep the music".into(),file_path:profile.join("retained.wav").display().to_string(),source:"local".into(),..Default::default()}])?;
 let plugin=profile.join("plugin-marker.txt");fs::write(&plugin,"retained local plugin")?;
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.refresh_settings_projection();v.set_active_tool(Some(TitleBarTool::Settings),cx);v.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::System;v}))})?;
 frame(h,cx).await?;anchor(h,"settings-backup",cx).await?;shot(h,cx,&out,"backup")?;
 let exp=profile.join("exported-settings.json");let (notice,err)=pick(h,cx,true,exp.clone(),&out).await?;anyhow::ensure!(err.is_empty()&&notice=="设置备份已导出","{notice}/{err}");let mut doc:Value=serde_json::from_str(&fs::read_to_string(&exp)?)?;anyhow::ensure!(doc["schemaVersion"]==2&&doc["themeLibrary"]["schemaVersion"]==1);shot(h,cx,&out,"export")?;
 let flat=profile.join("legacy.json");fs::write(&flat,r#"{"theme":"dark","developerMode":true,"language":"en"}"#)?;let baseline=rt.app().settings().snapshot();let (_,e)=pick(h,cx,false,flat.clone(),&out).await?;anyhow::ensure!(e.is_empty(),"{e}");shot(h,cx,&out,"confirm")?;
 click(h,"settings-file-cancel",cx)?;wait(h,cx).await?;anyhow::ensure!(rt.app().settings().snapshot()==baseline);shot(h,cx,&out,"cancel")?;
 let(_,e)=pick(h,cx,false,flat,&out).await?;anyhow::ensure!(e.is_empty(),"{e}");click(h,"settings-file-confirm",cx)?;let(n,e)=wait(h,cx).await?;anyhow::ensure!(n=="设置备份已导入"&&e.is_empty(),"{n}/{e}");shot(h,cx,&out,"import")?;
 doc["settings"]["language"]=json!("en");doc["settings"]["developerMode"]=json!(true);doc["themeLibrary"]["activeTheme"]=json!({"kind":"plugin","pluginId":"absent","themeId":"night"});let v2=profile.join("theme-v2.json");fs::write(&v2,serde_json::to_vec_pretty(&doc)?)?;
 let(_,e)=pick(h,cx,false,v2.clone(),&out).await?;anyhow::ensure!(e.is_empty(),"{e}");rt.app().update_settings(|s|s.software_volume=0.29)?;confirmation(h,cx,"stale settings",&out).await?;click(h,"settings-file-confirm",cx)?;let(_,e)=wait(h,cx).await?;anyhow::ensure!(e.contains("变化"),"{e}");shot(h,cx,&out,"stale")?;
 pick(h,cx,false,v2,&out).await?;click(h,"settings-file-confirm",cx)?;let(_,e)=wait(h,cx).await?;anyhow::ensure!(e.is_empty(),"{e}");
 let invalid=profile.join("bad.json");fs::write(&invalid,"{bad")?;let after=rt.app().settings().snapshot();let (_,e)=pick(h,cx,false,invalid,&out).await?;anyhow::ensure!(e.is_empty(),"{e}");click(h,"settings-file-confirm",cx)?;let(_,e)=wait(h,cx).await?;anyhow::ensure!(!e.is_empty()&&rt.app().settings().snapshot()==after);shot(h,cx,&out,"invalid")?;
 anchor(h,"reset-settings",cx).await?;shot(h,cx,&out,"groups")?;
 for key in ["appearance","playback","lyrics","desktopLyrics"]{anchor(h,"reset-settings",cx).await?;let id=format!("settings-file-reset-{key}");click(h,&id,cx)?;let(_,e)=wait(h,cx).await?;anyhow::ensure!(e.is_empty(),"{e}");confirmation(h,cx,key,&out).await?;if key=="appearance"{shot(h,cx,&out,"reset-confirm")?;}click(h,"settings-file-confirm",cx)?;let(n,e)=wait(h,cx).await?;anyhow::ensure!(e.is_empty()&&n.ends_with("已恢复默认"),"{n}/{e}");}shot(h,cx,&out,"reset")?;
 h.update(cx,|_,w,_|w.remove_window())?;drop(rt);let reopened=TwilightRuntime::new(config())?;let v=serde_json::to_value(reopened.app().settings().snapshot())?;let track=get_track_by_id(reopened.app().db(),"persisted")?.unwrap();let theme=fs::read_to_string(reopened.app().paths().data_dir.join("theme-library.json"))?;
 anyhow::ensure!(v["language"]=="en-US"&&v["softwareVolume"]==0.28&&v["lightAccentColor"]=="rose"&&v["developerMode"]==true&&v["lyricsAppearance"]["fontSize"]==18&&v["previousButtonAction"]=="restart"&&track.title=="Keep the music"&&fs::read_to_string(plugin)?=="retained local plugin");fs::write(out.join("native-result.json"),serde_json::to_vec_pretty(&json!({"profile":profile,"reopenedSettings":v,"reopenedTheme":serde_json::from_str::<Value>(&theme)?,"reopenedTrack":track.title,"exportFile":exp,"audioEngine":false,"hidden":true}))?)?;Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("settings fixture did not finish"))?
}
