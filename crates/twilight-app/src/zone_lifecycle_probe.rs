//! Exercise actual Zones buttons and dialogs on an invisible root window with two
//! independent loopback TLS receivers. PCM is decoded into memory; neither receiver
//! opens an output device or advertises a LAN service.
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use twilight_core::{
    hub::{SyncGroupCreateMember, SyncGroupCreateRequest},
    twilight_db::library::{TrackInput, upsert_tracks},
};
use twilight_shell::hub_pages::{SyncPhaseKind, ZonesAction, ZonesPageModel};
#[path = "../../twilight-core/tests/support/zone_receiver.rs"]
mod local;
use local::*;
type H = WindowHandle<TwilightDesktopApp>;
fn snap(h: H, name: &str, dir: &std::path::Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{hidden(w)?;let mut s=v.shared.lock().unwrap().zones.clone();
   anyhow::ensure!(s.active_dialog.is_none(),"do not capture invitations");
   s.bridge_host.invitation_uri=None;s.bridge_connect_input.clear();
   w.render_to_image()?.save(dir.join(format!("gpui-{name}.png")))?;
   fs::write(dir.join(format!("{name}.json")),serde_json::to_vec_pretty(&serde_json::json!({"zones":s,"hidden":true,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
   Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
async fn wait(
    h: H,
    cx: &mut AsyncApp,
    label: &str,
    mut f: impl FnMut(&ZonesPageModel) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..140 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, _| f(&v.shared.lock().unwrap().zones))? {
            return Ok(());
        }
    }
    let s = h.update(cx, |v, _, _| {
        let s = v.shared.lock().unwrap();
        format!(
            "busy={}, error={:?}, notice={:?}, groups={:?}",
            s.zones.busy,
            s.zones.error,
            s.zones.notice,
            s.zones
                .sync_groups
                .iter()
                .map(|g| (&g.phase, &g.error))
                .collect::<Vec<_>>()
        )
    })?;
    anyhow::bail!("{label}: {s}")
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..12 {
        let (b, hi) = h.update(cx, |_, w, c| {
            (
                c.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|b| b.first())
                    .copied(),
                w.viewport_size().height.as_f32() - 104.,
            )
        })?;
        if let Some(b) = b {
            let y = b[1] + b[3] / 2.;
            if y > 45. && y < hi {
                return click(h, id, cx);
            }
            cx.update_window(h.into(), |_, w, c| {
                w.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(px(250.), px(440.)),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(
                            px(0.),
                            px((370. - y).clamp(-600., 600.)),
                        )),
                        ..Default::default()
                    }),
                    c,
                );
            })?;
        }
        frame(h, cx).await?;
    }
    anyhow::bail!("control not visible: {id}")
}
pub fn run(out: PathBuf, mode:&str) -> anyhow::Result<()> {
    let independent=mode=="--independent"; let group_controls=mode=="--group-transport";
    anyhow::ensure!(!out.exists(), "请使用新的证据目录");
    fs::create_dir_all(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;
    let root = out.join("profile");
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = io.block_on(TwilightRuntime::bootstrap(cfg))?;
    rt.app().update_settings(|s| {
        s.watch_library = false;
        s.onboarding_completed = true;
        s.music_identification.setup = Some("declined".into());
        s.smtc_enabled = false;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
    })?;
    let wav = root.join("静音环回.wav");
    silence(&wav);
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "native-loopback".into(),
            file_key: "loopback-f".into(),
            title: "双房同步校验".into(),
            artist: "隔离资料".into(),
            file_path: wav.to_string_lossy().into(),
            duration: 4.,
            sample_rate: Some(48000),
            bits_per_sample: Some(16),
            channels: Some(2),
            codec: "WAV".into(),
            source: "local".into(),
            ..Default::default()
        }],
    )?;
    if group_controls{
        let second=root.join("第二首环回.wav");silence(&second);
        upsert_tracks(rt.app().db(),&[TrackInput{id:"next-loopback".into(),file_key:"next-loopback".into(),title:"双房同步校验 · 夜航".into(),artist:"隔离资料".into(),file_path:second.to_string_lossy().into(),duration:4.,sample_rate:Some(48000),bits_per_sample:Some(16),channels:Some(2),codec:"WAV".into(),source:"local".into(),..Default::default()}])?;
    }
    let a = MemoryReceiver::new(!independent);
    let b = MemoryReceiver::new(!independent);
    let (mut sa, mut sb, zb) = io.block_on(async {
        let sa = server(&root, "书房内存接收端", a.clone()).await;
        let sb = server(&root, "客厅内存接收端", b.clone()).await;
        let za = rt
            .create_zone("书房", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
            .await?;
        let zb = rt
            .create_zone("客厅", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
            .await?;
        anyhow::ensure!(za.connect_error.is_none() && zb.connect_error.is_none());
        rt.zone_load_queue_from_query(&za.zone_id, "双房同步校验")
            .await?;
        if independent {
            rt.select_zone(&zb.zone_id).await?;
        } else {
            rt.create_sync_group(SyncGroupCreateRequest {
                name: "两房同步".into(),
                source_zone_id: za.zone_id.clone(),
                members: vec![
                    SyncGroupCreateMember {
                        zone_id: za.zone_id,
                        downstream_delay_ms: 0.,
                    },
                    SyncGroupCreateMember {
                        zone_id: zb.zone_id.clone(),
                        downstream_delay_ms: 8.,
                    },
                ],
            })
            .await?;
        }
        Ok::<_, anyhow::Error>((sa, sb, zb.zone_id))
    })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    let runtime = rt.clone();
    let root2 = root.clone();
    gpui_platform::application().run(move|cx|{
  gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
  cx.set_global(crate::desktop_session::SessionContext::new(Some(runtime.clone()),None,Default::default()));
  let mut opt=main_window_options(cx);opt.show=false;opt.focus=false;opt.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(860.)))));
  let h=cx.open_window_sync(opt,|w,c|c.new(|c|{let mut v=TwilightDesktopApp::new(None,w,c);v.runtime=Some(runtime.clone());v.set_active_tool(Some(TitleBarTool::Zones),c);v})).unwrap();
  cx.spawn(async move|cx|{
    let check=async{
     if independent{
        wait(h,cx,"solo ready",|s|s.ready&&!s.busy&&s.zones.len()==3&&s.sync_groups.is_empty()).await?;
        press(h,"zone-pp-1",cx).await?;
        wait(h,cx,"solo active",|s|s.zones.iter().any(|z|z.name=="书房"&&z.playing)).await?;
        anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().zones.zones.iter().any(|z|z.name=="客厅" && z.selected))?,"transport click changed the inspected zone");
        anyhow::ensure!(a.state.lock().lifetime_frames>0 && b.state.lock().lifetime_frames==0);
        snap(h,"solo-playing",&out,cx)?;
        press(h,"zone-seek-1",cx).await?;
        wait(h,cx,"solo seek",|s|s.zones.iter().any(|z|z.name=="书房"&&z.playing&&z.transport_clock.is_some_and(|(pos,_)|pos>1.4))).await?;
        press(h,"zone-pp-1",cx).await?;
        wait(h,cx,"solo paused",|s|s.zones.iter().any(|z|z.name=="书房"&&!z.playing&&z.transport_clock.is_some_and(|(pos,_)|pos>1.4))).await?;
        snap(h,"solo-paused",&out,cx)?;
        press(h,"zone-pp-1",cx).await?;
        wait(h,cx,"solo resume",|s|s.zones.iter().any(|z|z.name=="书房"&&z.playing)).await?;
        io.block_on(sa.shutdown());
        for _ in 0..16{frame(h,cx).await?;}
        h.update(cx,|v,_,c|v.handle_zones_action(ZonesAction::RefreshRemoteStatus,c))?;
        wait(h,cx,"solo offline",|s|s.zones.iter().any(|z|z.name=="书房"&&!z.playing&&!z.connected&&z.transport_error.is_some())).await?;
        snap(h,"solo-offline",&out,cx)?;
        press(h,"zone-card-connect-1",cx).await?;wait(h,cx,"reconnect opens",|s|s.active_dialog.is_some()).await?;
        press(h,"zone-dlg-cancel",cx).await?;wait(h,cx,"reconnect cancelled",|s|s.active_dialog.is_none()).await?;
        press(h,"zone-card-music-2",cx).await?;wait(h,cx,"empty receiver selected",|s|s.zones.iter().any(|z|z.name=="客厅"&&z.selected)).await?;
        for _ in 0..10{frame(h,cx).await?;}
        let (box_y,vh)=h.update(cx,|_,w,c|(c.global::<twilight_ui::audit::NativeUiAudit>().elements.get("zone-queue-search-in").and_then(|v|v.first()).map(|r|r[1]).unwrap_or(-10000.),w.viewport_size().height.as_f32()))?;
        anyhow::ensure!(box_y>40.&&box_y<vh-110.,"queue picker did not reveal input: {box_y}/{vh}");
        snap(h,"solo-choose-music",&out,cx)?;
        let a=a.state.lock();let b=b.state.lock();
        fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"studyFrames":a.lifetime_frames,"livingFrames":b.lifetime_frames,"flushes":a.flushes,"source":"48 kHz stereo WAV","receiver":"loopback memory only","uiSelected":"客厅","uiPlayed":"书房","hardware":false}))?)?;
        drop(a);drop(b);io.block_on(sb.shutdown());return Ok(());
     }
     wait(h,cx,"group load",|s|s.ready&&!s.busy&&s.sync_groups.len()==1).await?;
     if group_controls{
        press(h,"grp-pp-0",cx).await?;wait(h,cx,"both playing",|s|s.sync_groups.first().is_some_and(|g|g.playing)).await?;
        press(h,"grp-seek-0",cx).await?;wait(h,cx,"group seek in flight",|s|s.sync_groups.first().is_some_and(|g|g.playing&&g.transport_clock.is_some_and(|(p,_)|p>1.35))).await?;
        let f1=a.state.lock().media_frame;let f2=b.state.lock().media_frame;
        anyhow::ensure!(f1>65000&&f1==f2,"seek did not arm the two outputs at the same target");
        snap(h,"group-seek",&out,cx)?;
        let first=h.update(cx,|v,_,_|v.shared.lock().unwrap().zones.sync_groups[0].track_title.clone())?;
        press(h,"grp-next-0",cx).await?;
        for _ in 0..100{frame(h,cx).await?;if h.update(cx,|v,_,_|{let g=&v.shared.lock().unwrap().zones.sync_groups[0];g.playing&&g.track_title!=first})?{break;}}
        anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().zones.sync_groups[0].track_title!=first)?);
        snap(h,"group-next",&out,cx)?;
        press(h,"grp-pp-0",cx).await?;wait(h,cx,"group pause",|s|s.sync_groups.first().is_some_and(|g|!g.playing)).await?;
        let arms=a.state.lock().arms;press(h,"grp-seek-0",cx).await?;
        wait(h,cx,"group seek paused",|s|s.sync_groups.first().is_some_and(|g|!g.playing&&g.transport_clock.is_some_and(|(p,_)|p>1.35))).await?;
        anyhow::ensure!(a.state.lock().arms==arms&&a.state.lock().arm.is_none()&&b.state.lock().arm.is_none());snap(h,"group-paused",&out,cx)?;
        fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"bothArmMediaFrames":[f1,f2],"receiverRate":48000,"firstFrames":a.state.lock().lifetime_frames,"secondFrames":b.state.lock().lifetime_frames,"bothConfirmedPause":true,"hardware":false}))?)?;
        io.block_on(sb.shutdown());return Ok(());
     }
     b.state.lock().reject_arm=true;press(h,"grp-pp-0",cx).await?;
     wait(h,cx,"arm rejection",|s|s.sync_groups.first().is_some_and(|g|g.phase==SyncPhaseKind::Failed && g.error.is_some())).await?;
     snap(h,"arm-rejected",&out,cx)?;anyhow::ensure!(a.state.lock().cancels>0 && b.state.lock().cancels>0);
     b.state.lock().reject_arm=false;press(h,"grp-pp-0",cx).await?;wait(h,cx,"real play",|s|s.sync_groups.first().is_some_and(|g|g.playing)).await?;
     let before=a.state.lock().cancels;
     // The two server tasks run on the independent loopback-only Tokio executor.
     io.block_on(sb.shutdown());
     for _ in 0..40{frame(h,cx).await?;if a.state.lock().cancels>before{break;}}
     h.update(cx,|v,_,c|v.handle_zones_action(ZonesAction::RefreshRemoteStatus,c))?;
     wait(h,cx,"disconnected group",|s|s.sync_groups.first().is_some_and(|g|!g.playing && g.phase==SyncPhaseKind::Failed && g.members.iter().any(|m|!m.connected))).await?;
     snap(h,"member-offline",&out,cx)?;
     press(h,"grp-reconnect-0-1",cx).await?;frame(h,cx).await?;press(h,"zone-dlg-cancel",cx).await?;frame(h,cx).await?;
     anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().zones.active_dialog.is_none())?);
     let mut replacement=io.block_on(server(&root2,"新的客厅内存接收端",b.clone()));
     let uri=replacement.uri_for_host("127.0.0.1").to_uri_string();press(h,"grp-reconnect-0-1",cx).await?;frame(h,cx).await?;
     // Populate the same controller input as typing; never copy a secret to the system clipboard.
     h.update(cx,|v,_,c|v.handle_zones_action(ZonesAction::DialogUpdateInvitation(uri),c))?;
     frame(h,cx).await?;press(h,"zone-dlg-submit",cx).await?;wait(h,cx,"joined cancel",|s|s.active_dialog.is_none()&&s.sync_groups.first().is_some_and(|g|g.phase==SyncPhaseKind::Idle&&g.error.is_none())).await?;
     snap(h,"joined-recovery",&out,cx)?;
     let stats=|m:&Arc<MemoryReceiver>|{let s=m.state.lock();serde_json::json!({"frames":s.received,"prepare":s.prepares,"arm":s.arms,"cancel":s.cancels})};
     fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"first":stats(&a),"second":stats(&b),"reconnectedZone":zb,"loopbackOnly":true,"output":"test-memory","nativeCapture":"bridge-pcm","soundDevice":false}))?)?;
     io.block_on(replacement.shutdown());Ok::<_,anyhow::Error>(())
    }.await;io.block_on(sa.shutdown());let _=io.block_on(runtime.shutdown_async());*done.lock().unwrap()=Some(check);cx.update(|c|c.quit());
  }).detach();
 });
    result.lock().unwrap().take().unwrap()
}

pub(crate) fn memory_output(
    fmt: twilight_core::twilight_bridge::BridgeAudioFormat,
) -> twilight_core::twilight_bridge::BridgeResult<
    Arc<dyn twilight_core::twilight_bridge::BridgeReceiverSink>,
> {
    if fmt.sample_rate != 48000
        || fmt.channels != 2
        || fmt.wire_format != twilight_core::twilight_bridge::BridgeWireFormat::Float32Le
    {
        return Err(
            twilight_core::twilight_bridge::BridgeError::InvalidArgument(
                "本测试接收端仅支持 48 kHz 双声道浮点 PCM".into(),
            ),
        );
    }
    Ok(MemoryReceiver::new(true))
}
