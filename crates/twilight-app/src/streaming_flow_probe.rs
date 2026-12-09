//! Independent from the sleeve clock. Samples the real home sections, then uses a
//! translated button edge and keyboard focus to traverse the real browse route.
use super::*;
#[path="streaming_credit_probe.rs"] mod credit;
use crate::discovery_pages::FlowCapture;
use twilight_ui::audit::NativeUiAudit;
fn capture(h:H,out:&Path,name:&str,ms:Option<f32>,cx:&mut AsyncApp)->anyhow::Result<Value>{
 let (v,image)=cx.update_window(h.into(),|_,w,cx|{
  anyhow::ensure!(w.is_visible()&&unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap());
  if let Some(t)=ms{cx.set_global(FlowCapture(t));}else if cx.try_global::<FlowCapture>().is_some(){cx.remove_global::<FlowCapture>();}
  {let a=cx.global_mut::<NativeUiAudit>();a.values.retain(|k,_|!k.starts_with("stream-section-")&&k!="stream-flow-focused");a.elements.retain(|k,_|!k.starts_with("stream-flow-hit-"));}
  w.refresh();w.draw(cx).clear(cx);let a=cx.global::<NativeUiAudit>();
  let sections=a.values.iter().filter_map(|(k,v)|Some((k.strip_prefix("stream-section-")?.to_string(),serde_json::from_str::<Value>(v).ok()?))).collect::<serde_json::Map<_,_>>();
  let targets=a.elements.iter().filter_map(|(k,bs)|Some((k.strip_prefix("stream-flow-hit-")?.to_string(),json!(bs.first()?)))).collect::<serde_json::Map<_,_>>();
  Ok::<_,anyhow::Error>((json!({"elapsed":ms,"sections":sections,"targets":targets,"focus":a.values.get("stream-flow-focused")}),w.render_to_image()?))
 })??;image.save(out.join(format!("{name}.png")))?;fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&v)?)?;Ok(v)
}
pub(super) fn press(h:H,p:gpui::Point<gpui::Pixels>,cx:&mut AsyncApp)->anyhow::Result<()> {cx.update_window(h.into(),|_,w,cx|{
 w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:p,..Default::default()}),cx);
 w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{position:p,button:gpui::MouseButton::Left,click_count:1,..Default::default()}),cx);
 w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{position:p,button:gpui::MouseButton::Left,click_count:1,..Default::default()}),cx);
})?; Ok(())}
fn body_is_detail(h:H,cx:&mut AsyncApp)->anyhow::Result<bool>{Ok(h.update(cx,|a,_,cx|a.discovery_pages.read(cx).observed()["detail"]==true)?)}
fn back(h:H,cx:&mut AsyncApp)->anyhow::Result<()> {let b=cx.update_window(h.into(),|_,_,cx|cx.global::<NativeUiAudit>().elements.get("tb-back").and_then(|s|s.first()).copied())?.context("titlebar back target")?;press(h,gpui::point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.)),cx)}
async fn at_detail(h:H,cx:&mut AsyncApp)->anyhow::Result<()> {for _ in 0..40{if body_is_detail(h,cx)?{return Ok(())}delay(cx,50).await}anyhow::bail!("real button did not open the daily playlist")}
fn key(h:H,name:&'static str,cx:&mut AsyncApp)->anyhow::Result<()> {cx.update_window(h.into(),|_,w,cx|{let stroke=gpui::Keystroke::parse(name)?;w.dispatch_keystroke(stroke.clone(),cx);w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke:stroke}),cx);Ok::<_,anyhow::Error>(())})??;Ok(())}
async fn controls(h:H,rt:&TwilightRuntime,out:&Path,cx:&mut AsyncApp)->anyhow::Result<Value>{
 cx.update_window(h.into(),|_,w,cx|w.blur(cx))?;let mut found=false;
 for _ in 0..100{key(h,"tab",cx)?;let focus=cx.update_window(h.into(),|_,w,cx|{cx.global_mut::<NativeUiAudit>().values.remove("stream-flow-focused");w.refresh();w.draw(cx).clear(cx);cx.global::<NativeUiAudit>().values.get("stream-flow-focused").cloned()})?;if focus.as_deref()==Some("disc-hero-open"){found=true;break}}
 anyhow::ensure!(found,"Tab did not reach hero-open");capture(h,out,"controls-focus",None,cx)?;key(h,"enter",cx)?;at_detail(h,cx).await?;delay(cx,400).await;back(h,cx)?;delay(cx,480).await;
 let mut clicked=false;for _ in 0..30 {let b=cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);cx.global::<NativeUiAudit>().elements.get("stream-flow-hit-disc-quick-1").and_then(|a|a.first()).copied()})?;
  if let Some(b)=b{let y=b[1]+b[3]*0.5;if (92. ..610.).contains(&y){capture(h,out,"controls-chart",None,cx)?;press(h,gpui::point(px(b[0]+b[2]*0.55),px(y)),cx)?;clicked=true;break}
  cx.update_window(h.into(),|_,w,cx|{w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(600.),px(385.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px((380.-y).clamp(-460.,460.)))),..Default::default()}),cx);})?;}delay(cx,70).await;}
 anyhow::ensure!(clicked,"second chart row did not scroll into view");for _ in 0..70{if let Some(q)=rt.app().playback().snapshot().window&&q.queue.total==225&&q.queue.index==1 {rt.app().playback().pause()?;let mut ids=vec![];for i in (0..225).step_by(200){ids.extend(twilight_core::twilight_db::queue::read_queue_page(rt.app().db(),&q.queue.id,i,200)?.items.into_iter().map(|t|t.track_id));}return Ok(json!({"total":225,"index":1,"ids":ids}))}delay(cx,60).await}anyhow::bail!("chart click did not commit 225 tracks at index 1")
}
pub(super) async fn run(h:H,rt:&Arc<TwilightRuntime>,out:&Path,hwnd:usize,cx:&mut AsyncApp)->anyhow::Result<()>{
 use twilight_core::MotionPreference::{Full,Off,Reduced};
 resize(h,hwnd,1180,cx).await?;route(h,cx).await?;let sparse=std::env::var_os("TWILIGHT_GPUI_FLOW_SPARSE").is_some();ready(h,"sections",json!(if sparse{1}else{3}),cx).await?;
 h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1180.,727.))??;
 crate::app_controller::navigation_motion_probe::resize(h,1180.,727.,cx).await?;
 set(h,rt,Full,cx).await?;
 if std::env::var_os("TWILIGHT_GPUI_FLOW_ARTIST").is_some(){return credit::run(h,rt,out,cx).await}
 if std::env::var_os("TWILIGHT_GPUI_FLOW_CONTROLS").is_some(){set(h,rt,Off,cx).await?;let q=controls(h,rt,out,cx).await?;fs::write(out.join("controls.json"),serde_json::to_vec_pretty(&json!({"completed":true,"keyboard":"opened daily playlist","queue":q}))?)?;return Ok(())}
 let mut cases=serde_json::Map::new();for t in [0,120,320,700,40]{let key=format!("rise-{t}");cases.insert(key.clone(),capture(h,out,&key,Some(t as f32),cx)?);}
 if sparse {let s=&cases["rise-120"]["sections"];anyhow::ensure!(s["duo"].is_null()&&s["chart"]["index"]==2&&s["chart"]["delay"]==60.&&s["shelf"]["index"]==3&&s["shelf"]["delay"]==120.,"bad sparse child indices: {s}");fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"sparse":true,"cases":cases}))?)?;return Ok(())}
 let target=|k:&str,id:&str|->anyhow::Result<[f32;4]>{Ok(serde_json::from_value(cases[k]["targets"][id].clone())?)};
 let stage=target("rise-40","legacy-stage-open")?;let idle=target("rise-700","legacy-stage-open")?;
 let outside=gpui::point(px(idle[0]+idle[2]-1.),px(stage[1]+stage[3]*0.5));anyhow::ensure!(outside.x.as_f32()>stage[0]+stage[2]+0.3,"shrink did not expose stage edge");
 press(h,outside,cx)?;delay(cx,90).await;anyhow::ensure!(!body_is_detail(h,cx)?,"unpainted edge accepted a click at {outside:?}");
 let b=target("rise-40","disc-hero-open")?;let rest=target("rise-700","disc-hero-open")?;
 let at=gpui::point(px(b[0]+b[2]*0.5),px(b[1]+b[3]-1.));anyhow::ensure!(at.y.as_f32()>rest[1]+rest[3],"not a moving edge {b:?} / {rest:?}");press(h,at,cx)?;at_detail(h,cx).await?;delay(cx,420).await;
 cx.update(|cx|{cx.remove_global::<FlowCapture>();});back(h,cx)?;
 let mut live=vec![];for i in 0..9 {let v=capture(h,out,&format!("return-{i}"),None,cx)?;if let Some(a)=v["sections"]["hero"]["alpha"].as_f64(){live.push(a)}if live.len()>1 && live.last().copied().unwrap_or_default()>=0.999{break} delay(cx,60).await;}
 anyhow::ensure!(live.iter().any(|a|*a<0.98)&&live.last().is_some_and(|a|*a>=0.999),"home did not restart and settle: {live:?}");
 for (mode,label) in [(Reduced,"reduced"),(Off,"off")]{set(h,rt,mode,cx).await?;let s=capture(h,out,label,Some(40.),cx)?;anyhow::ensure!(s["sections"]["hero"]["alpha"]==1. && s["sections"]["hero"]["y"]==0.);cases.insert(label.into(),s);}
 let q=controls(h,rt,out,cx).await?;fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"queue":q,"edge":[at.x.as_f32(),at.y.as_f32()],"returnAlpha":live,"missedScaledEdge":[outside.x.as_f32(),outside.y.as_f32()],"keyboard":"opened daily playlist","cases":cases}))?)?;Ok(())
}
