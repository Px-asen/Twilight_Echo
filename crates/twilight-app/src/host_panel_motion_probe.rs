use super::drawer_motion_probe::{click, input, resize};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
type H = WindowHandle<TwilightDesktopApp>;

async fn shoot(
    h: H,
    out: &Path,
    phase: &str,
    keys: &[String],
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut samples = Vec::new();
    let mut retargeted=false;
    loop {
        let (record,image)=cx.update_window(h.into(),|_,w,cx|{
            anyhow::ensure!(w.is_visible() && unsafe{GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap(),"capture would affect foreground");
            w.refresh();w.draw(cx).clear(cx);
            let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let states:Vec<_>=keys.iter().map(|k|audit.values.get(k).and_then(|s|serde_json::from_str::<Value>(s).ok())).collect();
            let data=json!({"ms":start.elapsed().as_secs_f64()*1000.,"states":states,"rail":audit.elements.get("hifi-tab-path"),"content":audit.elements.get("hifi-contents"),"scale":w.scale_factor(),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]});
            Ok::<_,anyhow::Error>((data,w.render_to_image()?))
        })??;
        if !retargeted && phase=="section-fast" && record["states"][0]["open"]==true && record["states"][0]["moving"]==true {
            click(h,"hifi-tab-tools",cx)?;retargeted=true;
        }
        if !retargeted && phase=="experience-reopen" && record["states"][0]["inert"]==true && record["states"][0]["moving"]==true {
            click(h,"tb-plug-fixture.motion-panel",cx)?;retargeted=true;
        }
        samples.push((record, image));
        if start.elapsed() > Duration::from_millis(590) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(3))
            .await;
    }
    let mut result = Vec::new();
    for (i, (mut frame, img)) in samples.into_iter().enumerate() {
        let file = format!("{phase}-{i:02}.png");
        img.save(out.join(&file))?;
        frame["file"] = file.into();
        result.push(frame);
    }
    fs::write(
        out.join(format!("{phase}.json")),
        serde_json::to_vec_pretty(&result)?,
    )?;
    Ok(result)
}
fn key(h: H, key: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let stroke = gpui::Keystroke::parse(key)?;
        w.dispatch_keystroke(stroke.clone(), cx);
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
    }
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move|cx|{
            let job=async{
                let h=cx.update(|cx|{let mut o=main_window_options(cx);o.focus=false;o.show=false;
                    cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
                h.update(cx,|v,w,cx|{
                    crate::capture::present_motion_fixture(w,1040.,720.)?;
                    v.dialogs_host.update(cx,|d,_|d.model.active_dialog=None);
                    v.shell.update(cx,|s,cx|{
                        let m=&mut s.model;m.hifi.open=false;m.queue.open=false;m.volume_drawer_open=false;
                        m.bar_motion_ms=280;m.playback.track_id=Some("a1".into());m.playback.title="01 · Daybreak".into();m.playback.artist="Mira Chen".into();m.hifi.sample_rate_hz=48000;m.hifi.bit_depth=16;
                        m.plugin_title_buttons=vec![twilight_shell::view_model::PluginTitleButton{plugin_id:"fixture.motion".into(),button_id:"panel".into(),title:"扩展面板".into(),active:false}];cx.notify();
                    });Ok::<_,anyhow::Error>(())
                })??;
                cx.background_executor().timer(Duration::from_millis(200)).await;resize(h,cx).await?;
                cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);})?;
                click(h,"pb-hifi",cx)?;cx.background_executor().timer(Duration::from_millis(360)).await;
                let ids=["path","output","dsp","tools","lyrics"];let roles=["signal","output","dsp","tools","lyrics"];let mut old=0;
                let mut receipt=Vec::new();let mid=|s:&Value|s["opacity"].as_f64().is_some_and(|a|a>0.002&&a<0.998);
                for next in [1,2,3,4,0]{
                    click(h,&format!("hifi-tab-{}",ids[next]),cx)?;
                    let phase=format!("section-{next}");
                    let frames=shoot(h,&out,&phase,&[format!("motion-drawer-hifi-{}",roles[next]),format!("motion-drawer-hifi-{}",roles[old])],cx).await?;
                    let entering=|f:&Value|{let s=&f["states"][0];s["open"]==true&&mid(s)};
                    let leaving=|f:&Value|{let s=&f["states"][1];s["inert"]==true&&mid(s)};
                    let target=frames.iter().find(|f|entering(f)).ok_or_else(||anyhow::anyhow!("{phase} no live entering frame"))?;
                    anyhow::ensure!(frames.iter().any(leaving),"{phase} missing retained old section");
                    anyhow::ensure!((target["states"][0]["offset"].as_f64().unwrap()>0.)==(next>old),"{phase} wrong direction");
                    let last=&frames.last().unwrap()["states"];anyhow::ensure!(last[0]["open"]==true&&last[0]["opacity"]==1.&&last[1]["opacity"]==0.);
                    receipt.push(phase);old=next;
                }
                click(h,"hifi-tab-output",cx)?;
                let fast=shoot(h,&out,"section-fast",&["motion-drawer-hifi-output".into(),"motion-drawer-hifi-tools".into(),"motion-drawer-hifi-signal".into()],cx).await?;
                anyhow::ensure!(fast.iter().any(|f|f["states"][0]["moving"]==true) && fast.last().unwrap()["states"][1]["open"]==true,"rapid switch did not reach tools");
                anyhow::ensure!(fast.iter().filter(|f|f["states"][1]["open"]==true).all(|f|f["states"][2]["inert"]==false),"stale older section was kept");
                input(h,gpui::point(px(30.),px(420.)),cx)?;
                cx.background_executor().timer(Duration::from_millis(330)).await;
                let opener="tb-plug-fixture.motion-panel";
                let fly=["motion-experience-flyout".to_string()];
                click(h,opener,cx)?;
                let return_to=cx.update_window(h.into(),|_,w,cx|w.focused(cx))?;
                let enter=shoot(h,&out,"experience-enter",&fly,cx).await?;
                anyhow::ensure!(enter.iter().any(|f|{let s=&f["states"][0];s["open"]==true&&mid(s)&&s["offset"].as_f64().unwrap_or(0.)>0.}),"flyout snapped on open");
                let first=cx.update_window(h.into(),|_,w,cx|w.focused(cx))?;
                key(h,"tab",cx)?;anyhow::ensure!(first==cx.update_window(h.into(),|_,w,cx|w.focused(cx))?, "Tab escaped flyout");
                key(h,"shift-tab",cx)?;anyhow::ensure!(first==cx.update_window(h.into(),|_,w,cx|w.focused(cx))?,"Shift-Tab escaped flyout");
                click(h,"exp-flyout-close",cx)?;
                let leave=shoot(h,&out,"experience-leave",&fly,cx).await?;
                anyhow::ensure!(leave.iter().any(|f|{let s=&f["states"][0];s["inert"]==true&&mid(s)}),"flyout snapped on close");
                anyhow::ensure!(return_to==cx.update_window(h.into(),|_,w,cx|w.focused(cx))?,"opener focus not restored");
                click(h,opener,cx)?;cx.background_executor().timer(Duration::from_millis(340)).await;
                click(h,"exp-flyout-close",cx)?;
                let reopen=shoot(h,&out,"experience-reopen",&fly,cx).await?;
                anyhow::ensure!(reopen.iter().any(|f|f["states"][0]["inert"]==true)&&reopen.last().unwrap()["states"][0]["open"]==true,"closing flyout swallowed the underlying trigger");
                key(h,"escape",cx)?;cx.background_executor().timer(Duration::from_millis(170)).await;
                anyhow::ensure!(!h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.experience_flyout_open)?);
                for (ms,label) in [(120,"reduced"),(0,"off")] {
                    h.update(cx,|v,_,cx|v.dialogs_host.update(cx,|d,_|d.motion_tier=ms))?;
                    click(h,opener,cx)?;
                    let frames=shoot(h,&out,&format!("experience-{label}"),&fly,cx).await?;
                    anyhow::ensure!(frames.last().unwrap()["states"][0]["open"]==true && frames.iter().all(|f|f["states"][0].is_null() || f["states"][0]["offset"]==0.),"{label} leaked motion");
                    if ms==120 {anyhow::ensure!(frames.iter().any(|f|mid(&f["states"][0])),"no reduced fade");}else{anyhow::ensure!(frames.iter().all(|f|f["states"][0]["moving"]!=true),"off did not snap");}
                    input(h,gpui::point(px(36.),px(460.)),cx)?;
                    cx.background_executor().timer(Duration::from_millis(180)).await;
                    anyhow::ensure!(!h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.experience_flyout_open)?,"scrim click did not dismiss");
                }
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"sections":receipt,"flyout":true,"tabTrap":true,"returnFocus":true,"escape":true}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *result.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
