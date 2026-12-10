//! Open the installed compatibility package through the real title bar. Every
//! mutation below originates in a pointer event handled by the production view.
use super::*;
use crate::desktop_session::SessionContext;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
type H = WindowHandle<TwilightDesktopApp>;
fn panel(h: H, cx: &mut AsyncApp) -> anyhow::Result<Option<Entity<super::echo_panel::Panel>>> {
    Ok(h.update(cx, |a, _, cx| {
        a.dialogs_host
            .read(cx)
            .experience_body
            .clone()
            .and_then(|v| v.downcast().ok())
    })?)
}
async fn wait(
    h: H,
    c: &mut AsyncApp,
    description: &str,
    p: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    let mut last = Value::Null;
    for _ in 0..120 {
        if let Some(e) = panel(h, c)? {
            last = e.update(c, |s, _| s.observed());
            if p(&last) {
                return Ok(last);
            }
        }
        c.background_executor()
            .timer(Duration::from_millis(80))
            .await;
    }
    anyhow::bail!("{description} timed out, last panel: {last}")
}
async fn click(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    let mut last = None;
    for _ in 0..60 {
        let rect = c.update_window(h.into(), |_, w, cx| {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .remove(id);
            w.refresh();
            w.draw(cx).clear(cx);
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .copied()
        })?;
        if rect.is_some() && rect == last {
            return super::drawer_motion_probe::click(h, id, c);
        }
        last = rect;
        c.background_executor()
            .timer(Duration::from_millis(65))
            .await;
    }
    anyhow::bail!("no stable clickable element: {id}")
}
async fn shot(h: H, out: &std::path::Path, name: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    c.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let data = out.join("profile");
    unsafe { std::env::set_var("TWILIGHT_GPUI_PROFILE", &data) };
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&data, None);
    let bundled = out.join("bundled");
    fs::create_dir_all(&bundled)?;
    cfg.bundled_plugins_dir = Some(bundled);
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.developer_mode = true;
        s.onboarding_completed = true;
        s.watch_library = false;
        s.theme = if std::env::var_os("TWILIGHT_GPUI_ECHO_DARK").is_some() {
            twilight_theme::ThemeMode::Dark
        } else {
            twilight_theme::ThemeMode::Light
        };
    })?;
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/compat/echo-assistant");
    let host_runtime = tokio::runtime::Runtime::new()?;
    host_runtime.block_on(async {
        rt.choose_metadata_setup(false).await?;
        rt.plugin_manager()
            .install_dev_directory(&src, true)
            .await?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager()
            .ensure_plugin_active(super::echo_panel::ID)
            .await?;
        Ok::<_, anyhow::Error>(())
    })?;
    {
        use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
        let mut tracks = Vec::new();
        for (i, title) in ["Northern Pier", "Meridian"].iter().enumerate() {
            tracks.push(TrackInput {
                id: format!("echo-{i}"),
                source: "local".into(),
                title: title.to_string(),
                artist: "Rowan".into(),
                album: "Coast".into(),
                file_path: out
                    .join(format!("song-{i}.flac"))
                    .to_string_lossy()
                    .into_owned(),
                genre: if i == 0 { "Ambient" } else { "" }.into(),
                sample_rate: Some(if i == 0 { 96000 } else { 44100 }),
                bits_per_sample: Some(if i == 0 { 24 } else { 16 }),
                is_hi_res: i == 0,
                is_lossless: i == 0,
                codec: if i == 0 { "FLAC" } else { "MP3" }.into(),
                ..Default::default()
            });
        }
        upsert_tracks(rt.app().db(), &tracks)?;
    }
    fs::write(out.join("step.txt"), "installed, active, library seeded")?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
  gpui_tokio::init(cx);cx.set_quit_mode(QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default()); SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
  cx.spawn(async move|c|{let done=async{
     fs::write(out.join("step.txt"),"GPUI event loop ready")?;
     let h=c.update(|cx|{let mut opt=main_window_options(cx);opt.show=false;opt.focus=false;cx.open_window_sync(opt,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
     fs::write(out.join("step.txt"),"window created")?;
     h.update(c,|a,w,cx|{crate::capture::present_motion_fixture(w,1100.,720.)?;a.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins,cx);Ok::<_,anyhow::Error>(())})??;fs::write(out.join("step.txt"),"opened")?;super::navigation_motion_probe::resize(h,1100.,720.,c).await?;
     let title_id="tb-plug-com.twilightecho.compat.echo-echo-assistant-titlebar";
     shot(h,&out,"main-shell",c).await?;fs::write(out.join("step.txt"),"main shell rendered")?;click(h,title_id,c).await?;fs::write(out.join("step.txt"),"clicked titlebar")?;let empty=wait(h,c,"welcome",|v|v["ready"]==true && v["busy"]==false).await?;anyhow::ensure!(empty["sessions"]==0);shot(h,&out,"welcome",c).await?;
     click(h,"echo-history",c).await?;wait(h,c,"history",|v|v["sheet"]=="history").await?;shot(h,&out,"history-empty",c).await?;click(h,"echo-dismiss",c).await?;
     click(h,"echo-new",c).await?;let s=wait(h,c,"new session",|v|v["sessions"]==1 && v["busy"]==false).await?;let id=s["id"].as_str().unwrap();
     click(h,"echo-history",c).await?;wait(h,c,"new history",|v|v["sheet"]=="history").await?;shot(h,&out,"history-new",c).await?;click(h,"echo-dismiss",c).await?;
     click(h,"echo-task-quality",c).await?;let report=wait(h,c,"local report",|v|v["scanned"]==2 && v["busy"]==false && v["active"]==false).await?;shot(h,&out,"quality",c).await?;
     click(h,"echo-history",c).await?;wait(h,c,"real history",|v|v["sheet"]=="history").await?;shot(h,&out,"history",c).await?;click(h,&format!("echo-remove-{id}"),c).await?;shot(h,&out,"delete-confirm",c).await?;
     click(h,"echo-delete-cancel",c).await?;click(h,&format!("echo-open-{id}"),c).await?;wait(h,c,"original session",|v|v["sheet"]=="chat" && v["scanned"]==2).await?;
     click(h,"exp-flyout-close",c).await?;c.background_executor().timer(Duration::from_millis(360)).await;click(h,title_id,c).await?;let reopened=wait(h,c,"remount stored report",|v|v["scanned"]==2 && v["busy"]==false).await?;
     click(h,"echo-history",c).await?;wait(h,c,"history",|v|v["sheet"]=="history").await?;click(h,&format!("echo-remove-{id}"),c).await?;click(h,"echo-delete-confirm",c).await?;let deleted=wait(h,c,"delete",|v|v["sessions"]==0&&v["busy"]==false).await?;
     fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"empty":empty,"created":s,"report":report,"reopened":reopened,"deleted":deleted}))?)?;
     Ok::<_,anyhow::Error>(())
   }.await;
   if let Err(error)=&done{let _=fs::write(out.join("failure.txt"),format!("{error:#}"));}
   *result.lock().unwrap()=Some(done);
   c.update(|cx|cx.quit());}).detach();
 });
    host_runtime.block_on(shutdown.shutdown_async())?;
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing app result"))?
}
