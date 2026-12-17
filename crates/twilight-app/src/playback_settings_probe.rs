//! Invisible production controller check. Uses an in-memory capture backend, without desktop integration.
use super::lyrics_settings_probe::{anchor, click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, WindowHandle};
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    name: &str,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        let state=v.shared.lock().unwrap();let rt=v.runtime.as_ref().unwrap();
        fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&serde_json::json!({"hidden":true,"telemetry":rt.app().playback().native().and_then(|n|n.engine.playback_info().ok()),"settings":rt.app().settings().snapshot(),"volume":rt.app().playback().snapshot().volume,"model":state.settings_workspace.playback,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn choose(
    h: WindowHandle<TwilightDesktopApp>,
    key: &str,
    index: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    click(h, &format!("settings-playback-{key}-trigger"), cx)?;
    frame(h, cx).await?;
    click(h, &format!("settings-playback-{key}-opt-{index}"), cx)?;
    frame(h, cx).await
}
async fn transition_choose(h:WindowHandle<TwilightDesktopApp>,key:&str,index:usize,cx:&mut AsyncApp)->anyhow::Result<()> {
    click(h,&format!("settings-transition-{key}-trigger"),cx)?;frame(h,cx).await?;
    click(h,&format!("settings-transition-{key}-opt-{index}"),cx)?;frame(h,cx).await
}
async fn dsd_choose(h:WindowHandle<TwilightDesktopApp>,key:&str,index:usize,cx:&mut AsyncApp)->anyhow::Result<()> {
    click(h,&format!("settings-dsd-{key}-trigger"),cx)?;frame(h,cx).await?;
    click(h,&format!("settings-dsd-{key}-opt-{index}"),cx)?;frame(h,cx).await
}
async fn engine_choose(h:WindowHandle<TwilightDesktopApp>,key:&str,index:usize,cx:&mut AsyncApp)->anyhow::Result<()> {
    click(h,&format!("settings-engine-{key}-trigger"),cx)?;frame(h,cx).await?;
    click(h,&format!("settings-engine-{key}-opt-{index}"),cx)?;frame(h,cx).await
}
async fn engine_number(h:WindowHandle<TwilightDesktopApp>,field:&str,text:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    click(h,&format!("settings-engine-{field}"),cx)?;key(h,"ctrl-a",cx)?;
    for c in text.chars(){key(h,match c{'0'=>"0",'1'=>"1",'2'=>"2",'3'=>"3",'4'=>"4",'5'=>"5",'6'=>"6",'7'=>"7",'8'=>"8",'9'=>"9",'.'=>".",'-'=>"-",_=>anyhow::bail!("unsupported numeric key")},cx)?;}
    frame(h,cx).await?;frame(h,cx).await
}
fn engine_display(h:WindowHandle<TwilightDesktopApp>,backend:&str,exclusive:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
    h.update(cx,|v,_,cx| {
        let mut s=v.shared.lock().unwrap();
        s.settings_workspace.playback.backend=backend.into();
        s.settings_workspace.playback.exclusive=exclusive;
        drop(s);v.sync_shell_chrome(cx);cx.notify();
    })?;
    cx.update_window(h.into(),|_,w,cx|{w.simulate_next_frame(cx);w.refresh();let _=w.draw(cx);})?;
    Ok(())
}
async fn recovery_scenes(h: WindowHandle<TwilightDesktopApp>, rt: &TwilightRuntime, out: &std::path::Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use twilight_core::playback::{AudioRecoveryKind as Kind, AudioRecoveryPhase as Phase};
    let refresh = |cx: &mut AsyncApp| h.update(cx, |v,_,cx| {v.refresh_settings_projection();v.sync_shell_chrome(cx);cx.notify();});
    let section = "audio-troubleshooting";
    anchor(h,section,cx).await?;
    snap(h,"unavailable",out,cx)?;
    rt.app().update_settings(|s| {s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();})?;
    let engine=Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    refresh(cx)?;anchor(h,section,cx).await?;snap(h,"ready",out,cx)?;
    let original=engine.host_pid().ok_or_else(||anyhow::anyhow!("requires isolated audio host"))?;
    anyhow::ensure!(rt.app().playback().confirm_audio_recovery()?);
    refresh(cx)?;frame(h,cx).await?;snap(h,"confirming",out,cx)?;
    h.update(cx, |v,w,cx|v.audio_recovery_command(twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::ConfirmWindowsAudio(false),w,cx))?;
    refresh(cx)?;frame(h,cx).await?;snap(h,"cancelled",out,cx)?;
    anyhow::ensure!(engine.host_pid()==Some(original));
    let failure=rt.app().t("audioRecovery.windows.failed");
    anyhow::ensure!(rt.app().recover_audio(Kind::WindowsServices,||Err(twilight_core::tae::TaeError::EngineOperation(failure))).is_err());
    refresh(cx)?;frame(h,cx).await?;snap(h,"failed",out,cx)?;
    let retry_pid=engine.host_pid();
    click(h,"settings-recovery-engine",cx)?;
    let start=Instant::now();
    while start.elapsed()<Duration::from_secs(15){
        frame(h,cx).await?;
        if rt.app().playback().audio_recovery_state().phase==Phase::Succeeded && h.update(cx,|v,_,_|!v.shared.lock().unwrap().settings_workspace.playback.pending)?{break}
    }
    anyhow::ensure!(rt.app().playback().audio_recovery_state().phase==Phase::Succeeded && engine.host_pid()!=retry_pid,"button did not restart the audio host");
    anyhow::ensure!(engine.playback_info()?.output_info.actual_backend=="bridge-pcm","unexpected output route");
    snap(h,"recovered",out,cx)?;
    // Native pickers are intentionally not opened by background checks.
    let path=twilight_core::audio_diagnostics::export(rt.app(),&out.join("diagnostics.md"))?;
    let report:serde_json::Value=serde_json::from_slice(&fs::read(path.with_extension("json"))?)?;
    anyhow::ensure!(path.is_file() && report["snapshot"]["recovery"]["phase"]=="succeeded"
        && report["events"].as_array().unwrap().iter().any(|e|e["event"]=="audio.recovery.before"),"missing diagnostic records");
    h.update(cx,|v,w,cx| v.handle_settings_domain_event(super::settings_controller::Event::AudioDiagnosticsSaved(Ok(path.display().to_string())),w,cx))?;
    frame(h,cx).await?;snap(h,"diagnostics-saved",out,cx)?;
    let revision=h.update(cx,|v,_,_|v.shared.lock().unwrap().settings_workspace.playback.recovery.export_revision)?;
    h.update(cx,|v,w,cx|v.audio_recovery_command(twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::DismissAudioDiagnostics(revision),w,cx))?;
    anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().settings_workspace.playback.recovery.export_path.is_empty())?);
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> { run_selected(out,false) }
pub fn run_selected(out: PathBuf,recovery_only:bool) -> anyhow::Result<()> {run_mode(out,recovery_only,false,false)}
pub fn run_dsp(out:PathBuf)->anyhow::Result<()> {run_mode(out,false,true,false)}
pub fn run_eq(out:PathBuf)->anyhow::Result<()> {run_mode(out,false,true,true)}
fn run_mode(out: PathBuf,recovery_only:bool,dsp_only:bool,eq_only:bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
        // Construct the real root window on the normal synchronous GPUI startup stack.
        // The multi-scene evidence future should not reserve its variants during startup.
        let setup=(|| -> anyhow::Result<_> {
                let rt=TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(out.join("profile"),None))?;
                rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.smtc_enabled=false;})?;
                if dsp_only {
                    rt.app().update_settings(|s|{s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();})?;
                    if eq_only {
                        let text=r#"{"type":"vendor","id":"fixture-v","data":{"name":"Fixture"}}
{"type":"product","id":"fixture-p","data":{"name":"Studio Reference","vendor_id":"fixture-v"}}
{"type":"eq","id":"fixture-eq","data":{"product_id":"fixture-p","author":"Fixture author","details":"Isolated reference curve","parameters":{"gain_db":-3.25,"bands":[{"type":"peak_dip","frequency":100,"gain_db":-2,"q":1.2}]}}}"#;
                        twilight_core::opra_catalog::Catalog::cache(text,&rt.app().paths().data_dir.join("opra/database_v1.jsonl"))?;
                        rt.app().update_settings(|s|{
                            s.audio_eq_presets=vec![serde_json::from_value(serde_json::json!({"id":"studio","name":"Studio L/R","eqMode":"parametric","eqPreamp":-4.25,"eqBands":[{"frequency":400,"gain":2,"q":1.3,"filterType":"peak","enabled":true,"channelMask":1},{"frequency":1800,"gain":-2,"q":1.0,"filterType":"highShelf","enabled":true,"channelMask":2}]})).unwrap()];
                        })?;
                    }
                    rt.app().attach_native_engine(Arc::new(twilight_core::tae::Engine::new()?))?;
                    // A virtual Bridge endpoint is unknown to hardware discovery on startup.
                    // Explicitly negotiate the isolated route before testing any DSP operation.
                    rt.app().playback().edit_output_parameter(rt.app().settings(),twilight_core::playback::OutputChange::BufferFrames(0))?;
                    use twilight_ui::workspaces::settings_workspace::{DspSetting as D,PlaybackSettingsCommand as C};
                    crate::playback_settings::apply(rt.app(),&C::Dsp(D::Master(false)))?;
                    anyhow::ensure!(rt.app().playback().native().unwrap().engine.playback_info()?.output_info.actual_backend=="bridge-pcm");
                }
                let h={
                    if recovery_only || dsp_only {cx.set_global(crate::desktop_session::SessionContext::new(Some(rt.clone()),None,Default::default()));}
                    let mut options=main_window_options(cx);options.show=false;options.focus=false;
                    options.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));
                    cx.open_window_sync(options,|w,cx|cx.new(|cx|{
                        let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.refresh_settings_projection();
                        v.set_active_tool(Some(TitleBarTool::Settings),cx);v.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::Playback;v
                    }))?
                };
            Ok((rt,h))
        })();
        let (rt,h)=match setup{Ok(pair)=>pair,Err(e)=>{*finished.lock().unwrap()=Some(Err(e));cx.quit();return;}};
        cx.spawn(async move|cx|{
            let run=async{
                if eq_only {frame(h,cx).await?;Box::pin(eq_scenes(h,&rt,&out,cx)).await?;}else if dsp_only {frame(h,cx).await?;Box::pin(dsp_scenes(h,&rt,&out,cx)).await?;}else if recovery_only {
                    frame(h,cx).await?; recovery_scenes(h,&rt,&out,cx).await?;
                } else {
                frame(h,cx).await?;snap(h,"daily",&out,cx)?;
                choose(h,"playbackResumeMode",2,cx).await?;
                choose(h,"previousButtonAction",1,cx).await?;
                choose(h,"ncmPlaybackQuality",4,cx).await?;
                click(h,"settings-sleep-minutes",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"4",cx)?;key(h,"5",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                let saved=rt.app().settings().snapshot();anyhow::ensure!(saved.playback_resume_mode==twilight_core::PlaybackResumeMode::TrackAndPosition&&saved.previous_button_action==twilight_core::PreviousButtonAction::Previous&&saved.ncm_playback_quality==twilight_core::NcmPlaybackQuality::Hires&&saved.sleep_timer.default_minutes==45,"daily controls not persisted");
                snap(h,"edited",&out,cx)?;
                let blocker=rt.app().paths().settings_path.with_extension("json.tmp");fs::create_dir(&blocker)?;
                choose(h,"playbackResumeMode",0,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().playback_resume_mode==twilight_core::PlaybackResumeMode::TrackAndPosition,"failed save replaced mode");
                snap(h,"save-failed",&out,cx)?;fs::remove_dir(&blocker)?;
                choose(h,"playbackResumeMode",1,cx).await?;
                anchor(h,"audio-output",cx).await?;snap(h,"output",&out,cx)?;
                // Missing engine disables native route controls, while software gain remains editable.
                click(h,"settings-software-volume",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"2",cx)?;key(h,"5",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().playback().snapshot().volume==0.25,"volume input failed");
                h.update(cx,|v,_,cx|{v.refresh_settings_projection();v.sync_shell_chrome(cx);})?;
                anyhow::ensure!(rt.app().playback().snapshot().volume==0.25,"projection reset volume");
                click(h,"settings-exclusive-mode",cx)?;frame(h,cx).await?;anyhow::ensure!(!rt.app().settings().snapshot().audio_exclusive_mode,"disabled exclusive control changed state");
                snap(h,"volume",&out,cx)?;
                // BridgeCaptureBackend retains PCM in memory; no sound device or network receiver is opened.
                rt.app().update_settings(|s|s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm"))?;
                rt.app().attach_native_engine(Arc::new(twilight_core::tae::Engine::new()?))?;
                anyhow::ensure!(rt.app().playback().native().unwrap().engine.playback_info()?.output_info.actual_backend=="bridge-pcm","isolated route");
                h.update(cx,|v,_,cx|{v.refresh_settings_projection();v.sync_shell_chrome(cx);})?;
                anchor(h,"gapless",cx).await?;snap(h,"transitions",&out,cx)?;
                click(h,"settings-crossfade-seconds",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"4",cx)?;key(h,".",cx)?;key(h,"5",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                transition_choose(h,"crossfadeCurve",1,cx).await?;transition_choose(h,"crossfadeContent",1,cx).await?;
                click(h,"settings-gapless",cx)?;frame(h,cx).await?;
                anchor(h,"playback-policy",cx).await?;transition_choose(h,"playbackPolicy",1,cx).await?;transition_choose(h,"continuitySampleRate",2,cx).await?;
                let saved=rt.app().settings().snapshot();anyhow::ensure!(!saved.audio_processing.gapless&&saved.audio_processing.crossfade_seconds==4.5&&saved.audio_processing.crossfade_curve=="equal-power"&&saved.audio_processing.crossfade_content=="all"&&saved.audio_output_config.device_parameters["continuitySampleRate"]==96000,"transition controls not committed");
                anchor(h,"gapless",cx).await?;snap(h,"transitions-edited",&out,cx)?;
                fs::create_dir(&blocker)?;click(h,"settings-gapless",cx)?;frame(h,cx).await?;
                anyhow::ensure!(!rt.app().settings().snapshot().audio_processing.gapless&&!rt.app().playback().native().unwrap().dsp.confirmed_rack()?.0.processing.gapless,"failed save did not restore DSP");
                anyhow::ensure!(h.update(cx,|v,_,_|!v.shared.lock().unwrap().settings_workspace.playback.error.is_empty())?,"failed DSP write missing feedback");
                snap(h,"transitions-failed",&out,cx)?;fs::remove_dir(&blocker)?;
                click(h,"settings-gapless",cx)?;frame(h,cx).await?;anyhow::ensure!(rt.app().settings().snapshot().audio_processing.gapless,"DSP retry failed");
                click(h,"settings-crossfade-seconds",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"4",cx)?;key(h,".",cx)?;key(h,"2",cx)?;key(h,"5",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_processing.crossfade_seconds==4.25,"typed fractions were rounded to the spinner step");
                click(h,"settings-crossfade-seconds",cx)?;key(h,"up",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_processing.crossfade_seconds==4.5,"number spinner did not advance to the next step");
                anchor(h,"playback-policy",cx).await?;transition_choose(h,"playbackPolicy",0,cx).await?;
                anchor(h,"playback-transitions",cx).await?;click(h,"settings-playback-transitions",cx)?;frame(h,cx).await?;
                anchor(h,"dsd-routing",cx).await?;snap(h,"dsd",&out,cx)?;
                click(h,"settings-dsd-mode-auto",cx)?;frame(h,cx).await?;key(h,"end",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_processing.dsd_output_mode==twilight_core::tae::DsdMode::Native,"DSD radio keyboard");
                click(h,"settings-dsd-enabled",cx)?;frame(h,cx).await?;anchor(h,"dsd-routing",cx).await?;snap(h,"dsd-enabled",&out,cx)?;
                anchor(h,"dsd-route-upsampling",cx).await?;click(h,"settings-dsd-upsampling",cx)?;frame(h,cx).await?;
                anchor(h,"dsd-route-strict",cx).await?;click(h,"settings-dsd-strict",cx)?;frame(h,cx).await?;
                anchor(h,"pcm-to-dsd",cx).await?;dsd_choose(h,"pcmToDsdMode",2,cx).await?;
                let saved=rt.app().settings().snapshot();anyhow::ensure!(saved.audio_processing.dsd_route.enabled&&saved.audio_processing.dsd_route.strict_passthrough&&!saved.audio_processing.dsd_route.apply_to_pcm_to_dsd&&saved.audio_output_config.pcm_to_dsd_mode==twilight_core::tae::PcmToDsd::Dsd128,"DSD controls not committed");
                anchor(h,"dsd-route-upsampling",cx).await?;snap(h,"dsd-edited",&out,cx)?;
                fs::create_dir(&blocker)?;click(h,"settings-dsd-strict",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_processing.dsd_route.strict_passthrough,"failed DSD save accepted");
                snap(h,"dsd-failed",&out,cx)?;fs::remove_dir(&blocker)?;
                click(h,"settings-dsd-strict",cx)?;frame(h,cx).await?;anyhow::ensure!(!rt.app().settings().snapshot().audio_processing.dsd_route.strict_passthrough,"DSD retry failed");
                anchor(h,"dsd-routing",cx).await?;click(h,"settings-dsd-routing",cx)?;frame(h,cx).await?;
                anchor(h,"advanced-engine-parameters",cx).await?;snap(h,"engine",&out,cx)?;
                engine_choose(h,"preferredBufferSize",5,cx).await?;
                engine_choose(h,"routingMode",3,cx).await?;
                anchor(h,"advanced-engine-parameters",cx).await?;snap(h,"engine-upmix",&out,cx)?;
                for (field,value) in [("upmixCenterGain","0.754"),("upmixLfeGain","0.6"),("upmixLfeLowpassHz","160"),("upmixSurroundGain","0.7"),("upmixSideGain","0.4"),("upmixSurroundDelayMs","8.3")] {
                    engine_number(h,field,value,cx).await?;
                    anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters[field].as_f64()==Some(value.parse::<f64>()?),"live advanced number did not persist: {field}");
                }
                click(h,"settings-engine-upmixCenterGain",cx)?;key(h,"up",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters["upmixCenterGain"]==0.8,"advanced spinner lost fractional step");
                anchor(h,"advanced-engine-parameters",cx).await?;snap(h,"engine-edited",&out,cx)?;
                fs::create_dir(&blocker)?;engine_number(h,"upmixLfeGain","1.4",cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters["upmixLfeGain"]==0.6,"failed upmix save committed");
                anyhow::ensure!(h.update(cx,|v,_,_|!v.shared.lock().unwrap().settings_workspace.playback.error.is_empty())?,"advanced failure feedback missing");
                snap(h,"engine-failed",&out,cx)?;fs::remove_dir(&blocker)?;
                engine_number(h,"upmixLfeGain","0.9",cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters["upmixLfeGain"]==0.9,"advanced retry failed");
                // Conditional platform controls use display fixtures only. The real engine stays on Bridge.
                engine_display(h,"asio",false,cx)?;
                snap(h,"engine-asio",&out,cx)?;
                click(h,"settings-engine-asioOutputChannelStart",cx)?;key(h,"ctrl-a",cx)?;key(h,"1",cx)?;key(h,"6",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters["asioOutputChannelStart"]==15,"ASIO display offset");
                engine_display(h,"asio",false,cx)?;snap(h,"engine-asio-edited",&out,cx)?;
                engine_display(h,"wasapi",true,cx)?;snap(h,"engine-wasapi",&out,cx)?;
                click(h,"settings-engine-wasapi-push",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().audio_output_config.device_parameters["wasapiExclusivePushMode"]==true,"WASAPI switch");
                engine_display(h,"wasapi",true,cx)?;snap(h,"engine-wasapi-edited",&out,cx)?;
                anyhow::ensure!(rt.app().playback().native().unwrap().engine.playback_info()?.output_info.actual_backend=="bridge-pcm","conditional views switched real output");
                }
                rt.app().prepare_shutdown()?;
                h.update(cx,|_,w,_|w.remove_window())?;
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&serde_json::json!({"passed":true,"hidden":true,"hardwareExercised":false,"settings":rt.app().settings().snapshot()}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *finished.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());
        }).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe incomplete"))?
}

async fn wait_dsp(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp,step:&str,done:impl Fn(&twilight_ui::workspaces::settings_workspace::PlaybackSettingsModel)->bool)->anyhow::Result<()> {
    let started=Instant::now();
    loop{
        frame(h,cx).await?;
        let (ready,error)=h.update(cx,|v,_,_|{let state=v.shared.lock().unwrap();let m=&state.settings_workspace.playback;(!m.pending && done(m),m.error.clone())})?;
        anyhow::ensure!(error.is_empty(),"{step}: {error}");
        if ready{frame(h,cx).await?;return Ok(());}
        anyhow::ensure!(started.elapsed()<Duration::from_secs(10),"{step}: no acknowledgement");
    }
}
async fn dsp_anchor(h:WindowHandle<TwilightDesktopApp>,id:&str,cx:&mut AsyncApp)->anyhow::Result<()>{
    anchor(h,id,cx).await?;
    let mut previous=None;
    for _ in 0..3{
        let y=h.update(cx,|_,_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(&format!("settings-target-{id}")).and_then(|b|b.first()).map(|b|b[1]))?.ok_or_else(||anyhow::anyhow!("missing anchor {id}"))?;
        if (y-64.).abs()<1. || previous==Some(y){break}previous=Some(y);
        cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(740.),px(325.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(64.-y))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
        frame(h,cx).await?;
    }
    Ok(())
}
async fn dsp_scenes(h:WindowHandle<TwilightDesktopApp>,rt:&TwilightRuntime,out:&std::path::Path,cx:&mut AsyncApp)->anyhow::Result<()>{
    wait_dsp(h,cx,"initial native projection",|m|m.loaded && m.engine_available && m.backend=="bridge-pcm").await?;
    dsp_anchor(h,"dsp-master",cx).await?;snap(h,"dsp-off",out,cx)?;
    click(h,"settings-dsp-master",cx)?;wait_dsp(h,cx,"master",|m|m.dsp.processing["dspEnabled"]==true).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_processing.dsp_enabled,"master");
    click(h,"settings-dsp-node-eq",cx)?;wait_dsp(h,cx,"EQ",|m|m.dsp.processing["eqEnabled"]==true).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_processing.eq_enabled,"EQ signal node");
    dsp_anchor(h,"dsp-master",cx).await?;snap(h,"dsp-eq",out,cx)?;
    click(h,"settings-dsp-preset-headphone",cx)?;wait_dsp(h,cx,"preset",|m|m.dsp.processing["crossfeedEnabled"]==true && m.dsp.processing["eqEnabled"]==false).await?;
    let p=rt.app().settings().snapshot().audio_processing;
    anyhow::ensure!(p.crossfeed_enabled && !p.eq_enabled && p.crossfeed_strength==0.4,"headphone preset");
    snap(h,"dsp-headphone",out,cx)?;
    dsp_anchor(h,"volume-normalization",cx).await?;snap(h,"dsp-gain",out,cx)?;
    click(h,"settings-dsp.replay-trigger",cx)?;frame(h,cx).await?;click(h,"settings-dsp.replay-opt-2",cx)?;wait_dsp(h,cx,"gain",|m|m.dsp.processing["volumeNormalization"]=="album").await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_processing.volume_normalization==twilight_core::tae::ReplayGainMode::Album,"ReplayGain select");
    dsp_anchor(h,"crossfeed",cx).await?;
    click(h,"settings-dsp.strength",cx)?;key(h,"ctrl-a",cx)?;key(h,"3",cx)?;key(h,"7",cx)?;key(h,"enter",cx)?;wait_dsp(h,cx,"strength",|m|m.dsp.processing["crossfeedStrength"]==0.37).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_processing.crossfeed_strength==0.37,"37% did not commit as 0.37");
    snap(h,"dsp-crossfeed",out,cx)?;
    dsp_anchor(h,"fft-capture",cx).await?;snap(h,"dsp-decode",out,cx)?;
    dsp_anchor(h,"vst3-enabled",cx).await?;snap(h,"dsp-vst",out,cx)?;
    dsp_anchor(h,"dsp-master",cx).await?;click(h,"settings-dsp-equalizer",cx)?;frame(h,cx).await?;
    anyhow::ensure!(h.update(cx,|v,_,_|{let s=v.shared.lock().unwrap();s.active_tool==Some(TitleBarTool::Dsp)&&s.dsp_workspace.active_tab==twilight_ui::workspaces::AudioWorkspaceTab::Equalizer})?,"settings did not open the equalizer");
    snap(h,"dsp-open-equalizer",out,cx)?;Ok(())
}

async fn graphic_faders(
    h: WindowHandle<TwilightDesktopApp>,
    rt: &TwilightRuntime,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use super::dsp_knob_probe::{center, pointer};
    let saved = || rt.app().settings().snapshot().audio_processing;
    let undo = |cx: &mut AsyncApp| h.update(cx, |v, _, _| v.dsp_domain.undo_stack.len());
    let trigger = "dsp-workspace-opra-search-toggle";
    snap(h, "eq-graphic", out, cx)?;
    click(h, trigger, cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| v.shared.lock().unwrap().dsp_workspace.opra_search_open)?, "graphic EQ did not open device search");
    snap(h, "eq-graphic-search", out, cx)?;
    click(h, trigger, cx)?;
    frame(h, cx).await?;

    eq_visible(h, "dsp-workspace-fader-0", cx).await?;
    let before = undo(cx)?;
    let start = center(h, "dsp-workspace-fader-0", cx)?;
    pointer(h, start, "down", false, cx)?;
    frame(h, cx).await?;
    pointer(h, start + gpui::point(px(0.), px(14.)), "move", false, cx)?;
    frame(h, cx).await?;
    snap(h, "eq-fader-preview", out, cx)?;
    anyhow::ensure!(saved().eq_bands[0].gain == 0. && undo(cx)? == before, "drag saved before release");
    let outside = start + gpui::point(px(50.), px(35.));
    pointer(h, outside, "move", false, cx)?;
    pointer(h, outside, "up", false, cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(saved().eq_bands[0].gain == -9. && undo(cx)? == before + 1, "release outside did not commit once: {:?}", saved().eq_bands);
    for (suffix, dy, shift, expected) in [("1", -21., false, 5.4), ("2", 4., true, -0.1), ("preamp", 7., false, -1.8)] {
        let start = center(h, &format!("dsp-workspace-fader-{suffix}"), cx)?;
        let end = start + gpui::point(px(0.), px(dy));
        pointer(h, start, "down", shift, cx)?;
        pointer(h, end, "move", shift, cx)?;
        pointer(h, end, "up", shift, cx)?;
        frame(h, cx).await?;
        let db = if suffix == "preamp" { saved().eq_preamp } else { saved().eq_bands[suffix.parse::<usize>()?].gain };
        anyhow::ensure!(db == expected, "fader {suffix}: expected {expected}, got {db}");
    }
    snap(h, "eq-faders", out, cx)?;
    key(h, "up", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(saved().eq_preamp == -1.7, "arrow key did not nudge preamp");
    eq_visible(h, "dsp-workspace-eq-32b", cx).await?;
    click(h, "dsp-workspace-eq-32b", cx)?;
    frame(h, cx).await?;
    eq_visible(h, "dsp-workspace-fader-31", cx).await?;
    let high = center(h, "dsp-workspace-fader-31", cx)?;
    let bottom = high + gpui::point(px(0.), px(84.));
    let mut expected = saved().eq_bands;
    anyhow::ensure!(expected.len() == 32 && expected[31].frequency == 20000.);
    expected[31].gain = -18.;
    pointer(h, high, "down", false, cx)?;
    pointer(h, bottom, "move", false, cx)?;
    pointer(h, bottom, "up", false, cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(saved().eq_bands == expected, "32-band edit did not clamp only the last fader");
    snap(h, "eq-faders-32", out, cx)?;
    eq_visible(h, "dsp-workspace-eq-10b", cx).await?;
    click(h, "dsp-workspace-eq-10b", cx)?;
    frame(h, cx).await?;
    Ok(())
}

async fn eq_scenes(h:WindowHandle<TwilightDesktopApp>,rt:&TwilightRuntime,out:&std::path::Path,cx:&mut AsyncApp)->anyhow::Result<()>{
    wait_dsp(h,cx,"isolated Bridge",|m|m.loaded && m.engine_available && m.backend=="bridge-pcm").await?;
    dsp_anchor(h,"dsp-master",cx).await?;click(h,"settings-dsp-equalizer",cx)?;frame(h,cx).await?;
    graphic_faders(h,rt,out,cx).await?;
    click(h,"dsp-workspace-eq-preset",cx)?;frame(h,cx).await?;
    snap(h,"eq-graphic-presets",out,cx)?;
    click(h,"dsp-workspace-preset-new-name",cx)?;for c in ["r","e","f"]{key(h,c,cx)?;}frame(h,cx).await?;
    let blocker=rt.app().paths().settings_path.with_extension("json.tmp");fs::create_dir(&blocker)?;
    click(h,"dsp-workspace-preset-create",cx)?;frame(h,cx).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_eq_presets.len()==1 && h.update(cx,|v,_,_|!v.shared.lock().unwrap().dsp_workspace.eq_preset_error.is_empty())?,"failed save incorrectly succeeded");
    fs::remove_dir(blocker)?;click(h,"dsp-workspace-preset-create",cx)?;frame(h,cx).await?;
    let created=rt.app().settings().snapshot().audio_eq_presets.last().cloned().unwrap();anyhow::ensure!(created.name=="ref" && created.eq_mode=="graphic");
    click(h,&format!("dsp-workspace-preset-custom:{}-delete",created.id),cx)?;frame(h,cx).await?;
    click(h,"dsp-workspace-preset-custom:studio-apply",cx)?;frame(h,cx).await?;
    let native=rt.app().playback().native().unwrap();
    let rack=native.dsp.rack_state();anyhow::ensure!(rack.processing.eq_mode=="parametric" && rack.processing.eq_bands.len()==2 && rack.processing.eq_bands[0].channel_mask==Some(1) &&rack.processing.eq_bands[1].channel_mask==Some(2) && rack.processing.eq_preamp== -4.25,"Parametric preset not applied: {:?}",rack.processing.eq_bands);
    click(h,"dsp-workspace-peq-preset",cx)?;frame(h,cx).await?;snap(h,"eq-parametric-presets",out,cx)?;
    click(h,"dsp-workspace-preset-custom:studio-rename",cx)?;frame(h,cx).await?;
    click(h,"dsp-workspace-preset-custom:studio-name",cx)?;key(h,"ctrl-a",cx)?;for c in ["r","o","o","m"]{key(h,c,cx)?;}frame(h,cx).await?;click(h,"dsp-workspace-preset-custom:studio-confirm",cx)?;frame(h,cx).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_eq_presets[0].name=="room","rename not persisted");
    click(h,"dsp-workspace-preset-builtin:warm-delete",cx)?;frame(h,cx).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_eq_built_in_presets.as_ref().is_some_and(|p|p.len()==3));
    snap(h,"eq-edited-presets",out,cx)?;
    click(h,"dsp-workspace-preset-restore",cx)?;frame(h,cx).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_eq_built_in_presets.is_none());
    // On shorter windows the floating menu can cover its own trigger. Click the gutter.
    let gutter = gpui::point(px(12.), px(160.));
    super::dsp_knob_probe::pointer(h, gutter, "down", false, cx)?;
    super::dsp_knob_probe::pointer(h, gutter, "up", false, cx)?;
    frame(h,cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| {
        let s = v.shared.lock().unwrap();
        s.dsp_workspace.open_dropdown.is_none() && s.dsp_workspace.eq_mode == EqMode::Parametric
    })?, "preset menu did not dismiss in parametric mode");
    eq_visible(h,"dsp-workspace-peq-auto-preamp",cx).await?;click(h,"dsp-workspace-peq-auto-preamp",cx)?;frame(h,cx).await?;
    let auto=rt.app().settings().snapshot();anyhow::ensure!(auto.audio_eq_auto_preamp.as_ref().unwrap().manual_db==Some(-4.25)&&auto.audio_processing.eq_preamp == -2.5,"source RBJ target/manual ({:?}, {})",auto.audio_eq_auto_preamp,auto.audio_processing.eq_preamp);
    click(h,"dsp-workspace-peq-auto-preamp",cx)?;frame(h,cx).await?;
    anyhow::ensure!(rt.app().settings().snapshot().audio_processing.eq_preamp == -4.25);
    eq_visible(h,"dsp-workspace-opra-open",cx).await?;click(h,"dsp-workspace-opra-open",cx)?;frame(h,cx).await?;
    eq_visible(h,"dsp-workspace-opra-search",cx).await?;click(h,"dsp-workspace-opra-search",cx)?;for c in ["s","t","u","d","i","o"]{key(h,c,cx)?;}frame(h,cx).await?;
    eq_visible(h,"dsp-workspace-opra-app-fixture-eq",cx).await?;click(h,"dsp-workspace-opra-app-fixture-eq",cx)?;frame(h,cx).await?;
    let applied=rt.app().settings().snapshot();anyhow::ensure!(applied.headphone_compensation.enabled && applied.headphone_compensation.eq_id=="fixture-eq" && applied.audio_processing.eq_bands.len()==2);
    snap(h,"eq-opra-active",out,cx)?;
    eq_visible(h,"dsp-workspace-opra-disable",cx).await?;click(h,"dsp-workspace-opra-disable",cx)?;frame(h,cx).await?;
    anyhow::ensure!(!rt.app().settings().snapshot().headphone_compensation.enabled && rt.app().settings().snapshot().headphone_compensation.bands.len()==1);
    fs::write(out.join("eq-state.json"), serde_json::to_vec_pretty(&serde_json::json!({"processing":rack.processing,"graph":rack.graph,"settings":rt.app().settings().snapshot(),"audio":native.engine.playback_info()?.output_info.actual_backend}))?)?;
    Ok(())
}

async fn eq_visible(h:WindowHandle<TwilightDesktopApp>,id:&str,cx:&mut AsyncApp)->anyhow::Result<()>{
 let mut last=None;
 for _ in 0..15 {
    let (b,hi)=h.update(cx,|_,w,c|(c.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|b|b.first()).copied(),w.viewport_size().height.as_f32()-12.))?;
    last=b;let y=b.map(|b| b[1]+b[3]/2.);if y.is_some_and(|y|y>54. && y<hi){return Ok(());}
    // Send the wheel to the workbench gutter, not the plot (the plot owns its zoom gesture).
    let delta=y.map_or(-420.,|y|(hi*0.52-y).clamp(-580.,580.));
    cx.update_window(h.into(),|_,w,c|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(12.),px(445.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(delta))),..Default::default()}),c);Ok::<_,anyhow::Error>(())})??;
    frame(h,cx).await?;
 }
 anyhow::bail!("EQ control not visible: {id} at {last:?}");
}
