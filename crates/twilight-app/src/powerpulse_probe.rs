use super::*;
use gpui::AsyncApp;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use twilight_pages::dialogs::ExperienceFlyoutContent;
type H = WindowHandle<TwilightDesktopApp>;
fn wire(cx: &mut App) -> Value {
    cx.global::<twilight_ui::audit::NativeUiAudit>()
        .values
        .get("powerpulse-state")
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or(Value::Null)
}
async fn wait(
    h: H,
    cx: &mut AsyncApp,
    why: &str,
    p: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    let mut last = Value::Null;
    for _ in 0..100 {
        last = cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            wire(cx)
        })?;
        if p(&last) {
            return Ok(last);
        }
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
    }
    anyhow::bail!("{why}: {last}")
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(),|_,w,cx|{
        w.refresh();w.draw(cx).clear(cx);let a=cx.global::<twilight_ui::audit::NativeUiAudit>();let v=json!({"state":wire_read(a),"refresh":a.elements.get("powerpulse-refresh"),"dpi":w.scale_factor(),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]});
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok::<_,anyhow::Error>(v)
    })?
}
fn wire_read(a: &twilight_ui::audit::NativeUiAudit) -> Value {
    a.values
        .get("powerpulse-state")
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or(Value::Null)
}
fn data(a: u8, b: u8) -> Value {
    json!({"config":{"intervalSec":60,"updatedAt":"2026-12-02T06:20:00Z"},"devices":[
    {"kind":"system","id":"system","name":"本机电池","level":a,"charging":true},
    {"kind":"bluetooth","id":"headset","name":"Studio Headphones","level":b,"low":b<=20}]})
}
pub fn run_probe(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let active_tokio = tokio::runtime::Runtime::new()?;
    let profile = out.join("profile");
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    fs::create_dir_all(out.join("bundled"))?;
    cfg.bundled_plugins_dir = Some(out.join("bundled"));
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.developer_mode = true;
        s.onboarding_completed = true;
        s.watch_library = false;
    })?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/compat/powerpulse");
    // Select a real sandbox worker; don't observe the machine's devices here.
    use twilight_core::twilight_plugins::PluginIsolationMode;
    rt.plugin_manager()
        .set_isolation_mode(PluginIsolationMode::StrictWorker);
    active_tokio.block_on(async{
        rt.plugin_manager().install_dev_directory(&source,true).await?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(ID).await?;
        let contributions=rt.list_plugin_ui_contributions().await;
        anyhow::ensure!(contributions.iter().filter(|c|c.plugin_id==ID).count()==3,"expected title bar, settings, playback button");
        let state=rt.invoke_experience_request(ID,&json!({"command":"powerpulse.overview"})).await?;
        anyhow::ensure!(state["error"].as_str().is_some_and(|e|e.contains("尚未允许")) && state["devices"]==json!([]),"read without permission {state}");
        let fields=rt.invoke_plugin_command(ID,"powerpulse.overview",&[json!({"intervalSec":"60","readBattery":"false","showSystem":"on"})]).await?;
        anyhow::ensure!(fields["form"]["config"]["intervalSec"]==60);
        fs::write(out.join("installed.json"),serde_json::to_vec_pretty(&json!({"contributions":contributions,"state":state,"config":fields["form"]["config"]}))?)?;
        Ok::<_,anyhow::Error>(())
    })?;
    let slot = Arc::new(Mutex::new(None));
    let ret = slot.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{
            let result=async{
                let h=cx.update(|cx|{let mut o=main_window_options(cx);o.focus=false;o.show=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
                h.update(cx,|a,w,cx|{
                    crate::capture::present_motion_fixture(w,1040.,720.)?;
                    a.handle_plugins_domain_event(super::super::plugins_controller::Event::HydratePlugins,cx); Ok::<_,anyhow::Error>(())
                })??;
                super::super::drawer_motion_probe::resize(h,cx).await?;
                let key=format!("tb-plug-{ID}-powerpulse-titlebar");
                for _ in 0..100{
                    let got=cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&key)})?;
                    if got{break}cx.background_executor().timer(Duration::from_millis(60)).await;
                }
                super::super::drawer_motion_probe::click(h,&key,cx)?;
                wait(h,cx,"real panel refused without consent",|s|s["error"].as_str().is_some_and(|e|e.contains("尚未允许"))).await?;
                let mut evidence=serde_json::Map::new();
                evidence.insert("denied".into(),snap(h,&out,"denied",cx)?);
                let fix=cx.update(|cx|cx.new(|_|{let mut p=Panel::empty();p.fixture=Some([data(75,42),data(80,12),json!({"config":{"intervalSec":60,"updatedAt":"2026-12-02T06:20:00Z"},"devices":[]}),json!({"error":"Windows 拒绝读取蓝牙电量"})].into());p}));
                let fixture=fix.clone();h.update(cx,|a,_,cx|{a.dialogs_host.update(cx,|dh,cx|{dh.experience_body=Some(fixture.into());cx.notify()});fix.update(cx,|v,cx|v.refresh(true,cx));})?;
                wait(h,cx,"test-only normal battery",|s|s["levels"]==json!([75,42])).await?;evidence.insert("normal".into(),snap(h,&out,"normal",cx)?);
                super::super::drawer_motion_probe::click(h,"powerpulse-refresh",cx)?;
                wait(h,cx,"read in progress",|s|s["busy"]==true).await?;evidence.insert("busy".into(),snap(h,&out,"busy",cx)?);
                wait(h,cx,"new levels",|s|s["levels"]==json!([80,12])).await?;
                cx.background_executor().timer(Duration::from_millis(95)).await;evidence.insert("middle".into(),snap(h,&out,"middle",cx)?);
                cx.background_executor().timer(Duration::from_millis(165)).await;evidence.insert("low".into(),snap(h,&out,"low",cx)?);
                super::super::drawer_motion_probe::click(h,"powerpulse-refresh",cx)?;
                wait(h,cx,"no battery",|s|s["rows"]==0 && s["error"].is_null()).await?;evidence.insert("empty".into(),snap(h,&out,"empty",cx)?);
                super::super::drawer_motion_probe::click(h,"powerpulse-refresh",cx)?;
                wait(h,cx,"simulated OS refusal",|s|s["error"].as_str().is_some_and(|e|e.contains("Windows 拒绝"))).await?;evidence.insert("read-error".into(),snap(h,&out,"read-error",cx)?);
                drop(fix);
                h.update(cx,|a,_,cx|a.close_experience_flyout(cx))?;
                anyhow::ensure!(!h.update(cx,|a,_,cx|a.dialogs_host.read(cx).model.experience_flyout_open)?);
                for _ in 0..8{cx.background_executor().timer(Duration::from_millis(50)).await;cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx)})?;}
                super::super::drawer_motion_probe::click(h,&key,cx)?;
                wait(h,cx,"real reopened panel",|s|s["interval"]==60 && s["error"].as_str().is_some_and(|e|e.contains("尚未允许"))).await?;
                evidence.insert("reopened".into(),snap(h,&out,"reopened",cx)?);
                anyhow::ensure!(h.update(cx,|a,_,cx|matches!(a.dialogs_host.read(cx).model.experience_flyout.content,ExperienceFlyoutContent::PowerPulse))?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&evidence)?)?;Ok::<_,anyhow::Error>(())
            }.await;
            *slot.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no GPUI result"))?
}
