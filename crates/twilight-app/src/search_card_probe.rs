use super::*;
pub(super) async fn arrival(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    let start=Instant::now();let mut frames=vec![];
    while start.elapsed()<Duration::from_millis(360) {
        draw(h,c)?;
        let (alpha,image)=h.update(c,|_,w,cx|{
            let a=cx.global::<twilight_ui::audit::NativeUiAudit>().values["search-result-opacity"].parse::<f32>().unwrap();
            (a,w.render_to_image().unwrap())
        })?;
        frames.push((start.elapsed().as_secs_f64()*1000.,alpha,image));
        settle(c,14).await;
    }
    anyhow::ensure!(frames.iter().any(|(_,a,_)|*a>0.01&&*a<0.99),"search results had no arrival frames");
    anyhow::ensure!(frames.last().unwrap().1>0.999,"search results did not settle");
    let mut records=vec![];
    for(i,(ms,alpha,image)) in frames.into_iter().enumerate(){
        let name=format!("arrival-{i:02}.png");image.save(out.join(&name))?;
        records.push(json!({"ms":ms,"alpha":alpha,"file":name}));
    }
    fs::write(out.join("arrival.json"),serde_json::to_vec_pretty(&records)?)?;
    Ok(())
}
fn time(h:H,ms:u64,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|_,_,cx|{cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("search-card-clock-ms".into(),ms.to_string());})?;
    Ok(())
}
fn move_to(h:H,p:Point<Pixels>,c:&mut AsyncApp)->anyhow::Result<()> {
    c.update_window(h.into(),|_,w,cx|{w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);})?;
    Ok(())
}
fn snap_card(h:H,c:&mut AsyncApp,out:&Path,name:&str)->anyhow::Result<Value> {
    draw(h,c)?;
    let value=h.update(c,|_,w,cx|{
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut v=serde_json::from_str::<Value>(&a.values["search-collection-0-motion"]).unwrap();
        v["rect"]=json!(a.elements["search-collection-0-hit"][0]);
        w.render_to_image().unwrap().save(out.join(format!("{name}.png"))).unwrap();
        v
    })?;
    Ok(value)
}
pub(super) async fn run(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    let mut records=serde_json::Map::new();
    let away=point(px(550.),px(88.));
    move_to(h,away,c)?;settle(c,350).await;
    time(h,0,c)?;let rest=snap_card(h,c,out,"card-rest")?;
    let r=rect(h,"search-collection-0-hit",c)?;
    let center=point(px(r[0]+r[2]/2.),px(r[1]+r[3]/2.));
    move_to(h,center,c)?;draw(h,c)?;
    for ms in [0,40,130,260] {
        time(h,ms,c)?;
        let v=snap_card(h,c,out,&format!("card-hover-{ms}"))?;
        if ms==260 {anyhow::ensure!((v["y"].as_f64().unwrap()+4.).abs()<0.01,"card lift: {v}");}
        records.insert(format!("hover-{ms}"),v);
    }
    time(h,400,c)?;move_to(h,away,c)?;draw(h,c)?;time(h,440,c)?;
    let leaving=snap_card(h,c,out,"card-leave-mid")?;
    move_to(h,center,c)?;draw(h,c)?;
    let reversed=snap_card(h,c,out,"card-reversed")?;
    anyhow::ensure!((leaving["y"].as_f64().unwrap()-reversed["y"].as_f64().unwrap()).abs()<0.01,"hover reversal jumped");
    records.insert("reversal".into(),json!({"leaving":leaving,"reversed":reversed}));
    time(h,800,c)?;draw(h,c)?;
    for (i,pref) in ["reduced","off"].into_iter().enumerate() {
        h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(
            super::super::super::appearance_controller::Event::SettingsCommand(
                twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetMotionPreference(pref.into())
            ))))?;
        settle(c,180).await;time(h,1000+i as u64*400,c)?;
        move_to(h,away,c)?;draw(h,c)?;move_to(h,center,c)?;draw(h,c)?;
        let v=snap_card(h,c,out,&format!("card-{pref}"))?;
        anyhow::ensure!(v["duration"]==0. && v["moving"]==false && (v["y"].as_f64().unwrap()+4.).abs()<0.01,"{pref} retained a running lift: {v}");
        records.insert(pref.into(),v);
    }
    // This strip is above the resting bounds, so it requires translated hit testing.
    super::super::super::drawer_motion_probe::input(h,point(px(r[0]+r[2]/2.),px(r[1]-2.)),c)?;
    ready(h,c,"lifted card click opens album",|s|s["page"]=="albums"&&s["rows"]==5).await?;
    screenshot(h,c,out,"card-lifted-edge-click")?;
    desktop_snap(h,c,out,"card-lifted-edge-click").await?;
    records.insert("rest".into(),rest);
    records.insert("liftedEdgeOpensAlbum".into(),true.into());
    fs::write(out.join("cards.json"),serde_json::to_vec_pretty(&records)?)?;
    Ok(())
}
