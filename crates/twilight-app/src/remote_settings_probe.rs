//! Real loopback listener and native settings; no audio route, system input or visible windows.
use super::live_route_probe::press;
use super::lyrics_settings_probe::{anchor, frame, hidden, key};
use super::*;
use serde_json::{Value, json};
use std::{os::windows::process::CommandExt, path::Path};
use twilight_ui::workspaces::settings_workspace::ConnectionsSettingsCommand as C;
type H = WindowHandle<TwilightDesktopApp>;

fn command(h: H, action: C, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |v, w, cx| {
        v.handle_settings_domain_event(settings_controller::Event::Connections(action), w, cx)
    })?;
    Ok(())
}
fn connection(
    h: H,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<twilight_ui::workspaces::settings_workspace::ConnectionsSettingsModel> {
    Ok(h.update(cx, |v, _, _| {
        v.shared
            .lock()
            .unwrap()
            .settings_workspace
            .connections
            .clone()
    })?)
}
async fn ready(h: H, running: bool, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
    for _ in 0..50 {
        frame(h, cx).await?;
        let c = connection(h, cx)?;
        if c.remote_running == running && !c.remote_busy {
            return Ok(());
        }
    }
    anyhow::bail!("remote listener did not settle: {:?}", connection(h, cx)?)
}
fn shot(h: H, out: &Path, name: &str, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        let model=&v.shared.lock().unwrap().settings_workspace;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"connections":model.connections,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
pub fn run(out: PathBuf, busy_only: bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(profile.join("absent"));
    anyhow::ensure!(cfg.desktop_remote_bind_ip.is_loopback());
    let rt = TwilightRuntime::new(cfg)?;
    io.block_on(rt.choose_metadata_setup(false))?;
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.online_lyrics_fallback = false;
        s.smtc_enabled = false;
        s.remote_control_enabled = false;
        s.remote_control_native_opt_in = false;
        s.remote_control_port = port;
        s.theme = ThemeMode::Light;
        s.window_transparency = false;
    })?;
    let returned = Arc::new(Mutex::new(None));
    let done = returned.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx|{
            let result=async{
                let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.set_active_tool(Some(TitleBarTool::Settings),cx);{let mut s=v.shared.lock().unwrap();s.settings_workspace.active_section=SettingsSectionKey::Connections;s.settings_workspace.active_anchor=Some("external-connections".into());s.settings_workspace.anchor_revision+=1;}v}))})?;
                frame(h,cx).await?;
                anyhow::ensure!(io.block_on(rt.remote_listener_snapshot()).is_none());
                shot(h,&out,"off",cx)?;
                let old_bridge=io.block_on(rt.bridge_host_snapshot());
                let old_ncm=rt.ncm_listening_sync_status();
                command(h,C::ToggleRemoteControl(true),cx)?;
                let immediate=connection(h,cx)?;
                h.update(cx,|v,w,cx|v.handle_settings_domain_event(settings_controller::Event::ConnectionsPollReady{generation:0,operation_finished:false,ncm:old_ncm,remote:None,remote_err:Some("stale poll".into()),bridge:old_bridge},w,cx))?;
                let after_stale=connection(h,cx)?;
                let busy=json!({"immediateBusy":immediate.remote_busy,"stalePollIgnored":after_stale.remote_busy&&after_stale.remote_error.is_empty(),"beforeListener":true,"configured":rt.configured_desktop_remote()});
                fs::write(out.join("busy-immediate.json"),serde_json::to_vec_pretty(&busy)?)?;
                anyhow::ensure!(busy_only||busy["stalePollIgnored"]==true,"stale status poll interrupted remote operation");
                ready(h,true,cx).await?;
                let live=io.block_on(rt.remote_listener_snapshot()).ok_or_else(||anyhow::anyhow!("listener missing"))?;
                anyhow::ensure!(live.address.ip().is_loopback());
                fs::write(out.join("listener.json"),serde_json::to_vec_pretty(&json!({"address":"127.0.0.1","port":live.address.port(),"pin":live.pin,"fingerprint":live.tls_fingerprint}))?)?;
                anchor(h,"external-connections",cx).await?;
                shot(h,&out,"enabled-collapsed",cx)?;
                if !busy_only {
                    anyhow::ensure!(immediate.remote_busy,"remote operation is not marked busy until completion");
                    press(h,"remote-manual",false,cx).await?;shot(h,&out,"manual-click",cx)?;
                    anyhow::ensure!(connection(h,cx)?.remote_manual_open,"Click did not open remote manual");
                    key(h,"space",cx)?;frame(h,cx).await?;shot(h,&out,"manual-space",cx)?;
                    anyhow::ensure!(!connection(h,cx)?.remote_manual_open,"Space did not collapse remote manual");
                    key(h,"enter",cx)?;frame(h,cx).await?;shot(h,&out,"manual-enter",cx)?;
                    anyhow::ensure!(connection(h,cx)?.remote_manual_open,"Enter did not open remote manual");
                    anchor(h,"remote-pairing",cx).await?;shot(h,&out,"manual",cx)?;
                    let protocol=|action:&str,session:&str|->anyhow::Result<Value>{
                        let output=std::process::Command::new("node").args(["scripts/fixtures/remote-settings-protocol.cjs",action]).arg(out.join("listener.json")).arg(out.join(session)).creation_flags(0x08000000).output()?;
                        anyhow::ensure!(output.status.success(),"protocol {action}: {}",String::from_utf8_lossy(&output.stderr));
                        Ok(serde_json::from_slice(&output.stdout)?)
                    };
                    protocol("browser","browser-session.json")?;command(h,C::RefreshRemoteStatus,cx)?;frame(h,cx).await?;frame(h,cx).await?;
                    let browser=connection(h,cx)?;anyhow::ensure!(browser.remote_paired&&browser.remote_trusted_devices.is_empty());shot(h,&out,"browser-paired",cx)?;
                    let begin=protocol("begin","device-session.json")?;command(h,C::RefreshRemoteStatus,cx)?;frame(h,cx).await?;frame(h,cx).await?;
                    let pending=connection(h,cx)?;let req=pending.remote_pairing_requests.first().ok_or_else(||anyhow::anyhow!("pending device missing"))?;
                    anyhow::ensure!(req.verification_code==begin["verificationCode"].as_str().unwrap());shot(h,&out,"device-pending",cx)?;
                    press(h,&format!("settings-workspace-rem-allow-{}",req.id),false,cx).await?;frame(h,cx).await?;frame(h,cx).await?;
                    protocol("claim","device-session.json")?;command(h,C::RefreshRemoteStatus,cx)?;frame(h,cx).await?;frame(h,cx).await?;
                    let trusted=connection(h,cx)?;let dev=trusted.remote_trusted_devices.first().ok_or_else(||anyhow::anyhow!("trusted device missing"))?;shot(h,&out,"device-trusted",cx)?;
                    press(h,&format!("settings-workspace-rem-rev-{}",dev.id),false,cx).await?;frame(h,cx).await?;frame(h,cx).await?;
                    protocol("revoked","device-session.json")?;anyhow::ensure!(connection(h,cx)?.remote_trusted_devices.is_empty());shot(h,&out,"device-revoked",cx)?;
                }
                command(h,C::ToggleRemoteControl(false),cx)?;ready(h,false,cx).await?;anchor(h,"external-connections",cx).await?;shot(h,&out,"disabled",cx)?;
                rt.app().update_settings(|s|s.theme=ThemeMode::Dark)?;
                h.update(cx,|v,_,cx|{v.hydrate_appearance_from_runtime(cx);v.sync_shell_chrome(cx);cx.notify()})?;frame(h,cx).await?;shot(h,&out,"dark-disabled",cx)?;
                command(h,C::ToggleExternalConnections(false),cx)?;frame(h,cx).await?;
                anyhow::ensure!(!connection(h,cx)?.external_connections_open);
                h.update(cx,|v,_,_|{anyhow::ensure!(v.shared.lock().unwrap().settings_workspace.active_anchor.is_none(),"search anchor prevented disclosure close");Ok::<_,anyhow::Error>(())})??;
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"loopback":true,"busyOnly":busy_only,"immediateBusy":immediate.remote_busy,"completed":true}))?)?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())
            }.await;
            io.block_on(rt.set_desktop_remote_enabled(false)).ok();*done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
        }).detach();
    });
    returned
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe unfinished"))?
}
