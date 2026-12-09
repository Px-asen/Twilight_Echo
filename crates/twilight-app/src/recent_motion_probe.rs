//! Source-paired pointer and keyboard transitions in the actual history view.
use super::*;
fn clock(h:H,t:u64,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("control-transition-clock-ms".into(),t.to_string());
        w.refresh();w.draw(cx).clear(cx);
    })?;Ok(())
}
fn hover(h:H,p:Point<Pixels>,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);
        w.refresh();w.draw(cx).clear(cx);
    })?;Ok(())
}
fn paint(h:H,key:&str,cx:&mut AsyncApp)->anyhow::Result<Value>{
    let v=h.update(cx,|_,_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get(&format!("recent-motion:{key}")).cloned())?;
    Ok(serde_json::from_str(&v.ok_or_else(||anyhow::anyhow!("missing motion audit for {key}"))?)?)
}
pub(super) async fn run(h:H,rt:&TwilightRuntime,out:&Path,cx:&mut AsyncApp)->anyhow::Result<()> {
    use twilight_core::MotionPreference as M;
    let before=rt.app().playback().snapshot();let mut t=300;
    let outside=point(px(20.),px(110.));clock(h,t,cx)?;
    press(h,point_for(h,"stream-row-0",true,cx)?,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
    let mut tiers=serde_json::Map::new();
    for (tier,mode,ms) in [("full",M::Full,280),("reduced",M::Reduced,120),("off",M::Off,0)]{
        rt.app().update_settings(|s|s.motion_preference=mode)?;
        h.update(cx,|a,_,cx|a.sync_shell_chrome(cx))?;render(h,cx).await?;
        let mut rows=serde_json::Map::new();
        for (kind,hit,key) in [("plain","recent-selection-all","recent-selection-all"),("ghost","recent-selection-clear","recent-selection-clear"),
            ("button","recent-selection-trash","recent-selection-trash"),("row","stream-row-1","row-1-recent-1"),("selected","stream-row-0","row-0-recent-0"),
            ("checkbox-hover","recent-check-1","recent-check-1"),("checkbox-check","recent-check-1","recent-check-1")]{
            hover(h,outside,cx)?;t+=350;clock(h,t,cx)?;
            let from=paint(h,key,cx)?;let pos=point_for(h,hit,kind=="row"||kind=="selected",cx)?;
            hover(h,pos,cx)?;if kind=="checkbox-check"{press(h,pos,Modifiers::default(),false,cx)?;}
            let mut frames=serde_json::Map::new();
            for n in [0u64,60,120,150,240,300]{
                clock(h,t+n,cx)?;let mut v=paint(h,key,cx)?;
                if kind=="checkbox-check"{
                    let opacity=paint(h,"row-1-recent-1",cx)?["underlay"].as_f64().unwrap();
                    v["rowBeforeOpacity"]=json!(opacity);
                    if n==60&&tier=="full"{anyhow::ensure!(opacity>0.&&opacity<1.,"selected rail did not fade");}
                }
                anyhow::ensure!(v["tier"]==ms,"actual policy did not settle: {tier} {kind} {v}");
                if tier=="full"&&n==60&&matches!(kind,"row"|"button"|"checkbox-check"){capture(h,out,&format!("{kind}-60"),cx)?;}
                frames.insert(n.to_string(),v);
            }
            let last=&frames["300"];
            anyhow::ensure!(last["hover"]==true,"pointer failed to reach {kind}: {last}");
            let channel=if kind=="row"||kind=="checkbox-check"{"shadow"}else if kind=="checkbox-hover"{"edge"}else{"bg"};
            anyhow::ensure!(from[channel]!=last[channel],"{tier} {kind} {channel} did not change: {from} -> {last}");
            if tier=="full" || tier=="reduced"&&matches!(kind,"button"|"plain"|"ghost"|"selected"){
                anyhow::ensure!(frames["60"][channel]!=from[channel] && frames["60"][channel]!=last[channel],"{tier} {kind} lost midpoint: {}",frames["60"]);
            }else{anyhow::ensure!(frames["0"][channel]==last[channel],"{tier} {kind} should snap");}
            if kind=="checkbox-check"{stroke(h,"space",false,cx)?;expect_count(h,1,cx).await?;}
            rows.insert(kind.into(),json!({"from":from,"frames":frames}));t+=300;
        }
        // A playing row retains its border when selected; unlike ordinary rows it
        // has a separate current-track glass layer. Inspect the real paused fourth index.
        let current=rt.app().playback().snapshot().window.unwrap().current.unwrap().track_id;
        anyhow::ensure!(current=="recent-4","paused fixture not on its current row");
        let current_hit=point_for(h,"stream-row-4",true,cx)?;
        for selected in [false,true] {
            if selected{press(h,current_hit,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,2,cx).await?;}
            hover(h,outside,cx)?;t+=350;clock(h,t,cx)?;let rest=paint(h,"row-4-recent-4",cx)?;
            hover(h,current_hit,cx)?;t+=350;clock(h,t,cx)?;let over=paint(h,"row-4-recent-4",cx)?;
            anyhow::ensure!(rest["shadow"]==1. && over["shadow"]==1. && rest["bg"]==over["bg"],"current row lost its stable fill/outline");
            if tier=="full"&&selected{capture(h,out,"current-selected",cx)?;}
            rows.insert(if selected{"current-selected"}else{"current"}.into(),json!({"rest":rest,"over":over}));
        }
        press(h,current_hit,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
        if tier=="full"{
            let key="row-1-recent-1";
            hover(h,outside,cx)?;t+=350;clock(h,t,cx)?;
            hover(h,point_for(h,"stream-row-1",true,cx)?,cx)?;t+=60;clock(h,t,cx)?;
            let going=paint(h,key,cx)?["shadow"].as_f64().unwrap();
            hover(h,outside,cx)?;let turned=paint(h,key,cx)?["shadow"].as_f64().unwrap();
            t+=30;clock(h,t,cx)?;let back=paint(h,key,cx)?["shadow"].as_f64().unwrap();
            t+=70;clock(h,t,cx)?;let end=paint(h,key,cx)?["shadow"].as_f64().unwrap();
            anyhow::ensure!((going-turned).abs()<0.002 && back>0. && back<turned && end<0.002,"reversal jumped or took full duration: {going} {turned} {back} {end}");
            rows.insert("reversal".into(),json!([going,turned,back,end]));
        }
        tiers.insert(tier.into(),Value::Object(rows));
    }
    let after=rt.app().playback().snapshot();
    anyhow::ensure!(before.window.as_ref().map(|w|&w.queue)==after.window.as_ref().map(|w|&w.queue));
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"modes":tiers,"queueUnchanged":true}))?)?;Ok(())
}
