//! Compare five actual compositor frames with the same CSS times in Electron.
use super::*;
#[path="onboarding_primary_probe.rs"] mod primary;
#[path="onboarding_finish_probe.rs"] mod finish;
#[path="onboarding_usage_probe.rs"] mod usage;
use twilight_core::MotionPreference;
use twilight_pages::dialogs::onboarding::SkyCaptureTime;

pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_USAGE").is_some(){return usage::exercise(h,out,cx).await;}
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_FINISH").is_some(){return finish::exercise(h,out,rt,cx).await;}
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_DIGITS").is_some(){return digit_frames(h,out,cx).await}
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_PRIMARY").is_some(){return primary::exercise(h,out,cx).await;}
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_SCENES").is_some() {
        return steps(h,out,rt,cx).await;
    }
    let mut states = serde_json::Map::new();
    for (mode, pref, tier) in [
        ("full", MotionPreference::Full, 280),
        ("reduced", MotionPreference::Reduced, 120),
        ("off", MotionPreference::Off, 0),
    ] {
        rt.app().update_settings(|s| s.motion_preference = pref)?;
        h.update(cx, |app, _, cx| app.open_onboarding(cx))?;
        cx.background_executor()
            .timer(Duration::from_millis(420))
            .await;
        if tier == 280 {
            let mut live = vec![];
            for tick in 0..2 {
                let (pose, image) = cx.update_window(h.into(), |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                    let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
                    let pose = serde_json::from_str::<Value>(&a.values["welcome-sky"])?;
                    Ok::<_, anyhow::Error>((pose, w.render_to_image()?))
                })??;
                image.save(out.join(format!("sky-running-{tick}.png")))?;
                live.push(pose);
                if tick == 0 {
                    cx.background_executor()
                        .timer(Duration::from_millis(450))
                        .await;
                }
            }
            anyhow::ensure!(
                live[1]["poses"][3][4].as_f64().unwrap_or_default()
                    > live[0]["poses"][3][4].as_f64().unwrap_or_default(),
                "visible halo did not advance on the application clock"
            );
            fs::write(
                out.join("sky-running.json"),
                serde_json::to_vec_pretty(&live)?,
            )?;
        }
        for &ms in if tier == 280 {
            &[0, 8000, 18000][..]
        } else {
            &[8000][..]
        } {
            let (record, image) = cx.update_window(h.into(), |_, w, cx| {
                cx.set_global(SkyCaptureTime(ms as f32));
                w.refresh();
                w.draw(cx).clear(cx);
                let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
                let data = audit
                    .values
                    .get("welcome-sky")
                    .ok_or_else(|| anyhow::anyhow!("welcome background not rendered"))?;
                let mut record: Value = serde_json::from_str(data)?;
                record["viewport"] = json!([
                    w.viewport_size().width.as_f32(),
                    w.viewport_size().height.as_f32(),
                    w.scale_factor()
                ]);
                Ok::<_, anyhow::Error>((record, w.render_to_image()?))
            })??;
            let name = format!("onboarding-{mode}-{ms}");
            image.save(out.join(format!("{name}.png")))?;
            states.insert(name, record);
        }
    }
    fs::write(
        out.join("onboarding-motion.json"),
        serde_json::to_vec_pretty(&states)?,
    )?;
    for (name, s) in &states {
        anyhow::ensure!(
            s["effects"] == json!([1, 1, 1, 1, 1]),
            "{name}: missing CSS timelines: {s}"
        );
        let full = name.contains("-full-");
        anyhow::ensure!(
            s["poses"]
                .as_array()
                .is_some_and(|p| p.len() == 5 && p.iter().all(|x| x.is_array() == full)),
            "{name}: {s}"
        );
    }
    anyhow::ensure!(
        states["onboarding-full-0"]["poses"] != states["onboarding-full-18000"]["poses"],
        "full motion did not advance"
    );
    click(h, "onb-primary", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    let scene = h.update(cx, |a, _, cx| {
        a.dialogs_host
            .read(cx)
            .model
            .onboarding
            .as_ref()
            .map(|m| m.flow.scene)
    })?;
    anyhow::ensure!(
        scene == Some(twilight_core::onboarding::Scene::Usage),
        "welcome did not advance: {scene:?}"
    );
    Ok(())
}

fn rise_rows(a:&twilight_ui::audit::NativeUiAudit,w:&Window)->Value{
    let mut r=serde_json::Map::new();for(k,v)in &a.values{if let Some(id)=k.strip_prefix("onb-rise-")&&let Ok(p)=serde_json::from_str::<Value>(v)&&p["frame"]==w.layout_pass(){r.insert(id.into(),p);}}Value::Object(r)
}
async fn steps(h:H,out:&Path,rt:&TwilightRuntime,cx:&mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, cx| a.open_onboarding(cx))?;
    cx.background_executor()
        .timer(Duration::from_millis(500))
        .await;
    for (name, button, dir) in [("next", "onb-primary", 1.), ("back", "onb-back", -1.)] {
        click(h, button, cx)?;
        let now = Instant::now();
        let mut rows = vec![];
        let mut captured=[false;5];let mut picked=false;
        let mut frames = vec![];
        loop {
            let (s, image) = cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
                let mut s: Value = serde_json::from_str(
                    a.values
                        .get("welcome-depth")
                        .ok_or_else(|| anyhow::anyhow!("missing wizard content"))?,
                )?;
                s["number"]=serde_json::from_str(a.values.get("welcome-number").ok_or_else(||anyhow::anyhow!("missing step digits"))?)?;
                s["ms"] = json!(now.elapsed().as_secs_f32() * 1000.);
                s["rise"]=rise_rows(a,w);
                let phase = match s["phase"].as_str() {
                    Some("Exit") => Some(0),
                    Some("Enter") => Some(1),
                    _ => None,
                };
                let mut save=Vec::new();
                if let Some(i)=phase.filter(|&i|!captured[i]&&s["alpha"].as_f64().is_some_and(|a|a>0.12&&a<0.85)){save.push(i);}
                let rise=&s["rise"];let alpha=|k:&str|rise[k]["alpha"].as_f64().unwrap_or(-1.);
                if name=="next"&&rise["row-4"]["class"].as_str().is_some_and(|c|c.contains("onb-cards")){
                    let k=if alpha("row-2")>0.68&&alpha("row-2")<0.95&&alpha("row-4")<0.14{Some(2)}
                        else if !captured[3]&&alpha("card-3")>0.22&&alpha("card-1")-alpha("card-3")>0.12&&alpha("row-4")>0.55{Some(3)}
                        else if rise["card-3"]["active"]==false&&rise["card-3"]["age"].as_f64().is_some_and(|a|a>850.){Some(4)}else{None};
                    if let Some(i)=k.filter(|&i|!captured[i]){save.push(i);}
                }
                let image=if save.is_empty(){None}else{for &i in &save{captured[i]=true;}Some((save,w.render_to_image()?))};
                Ok::<_, anyhow::Error>((s, image))
            })??;
            if let Some(img) = image {
                frames.push(img)
            }
            rows.push(s);
            if name=="next"&&captured[3]&&!picked{click(h,"onb-usage-local",cx)?;picked=true;}
            if now.elapsed()>Duration::from_millis(1600) {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(13))
                .await;
        }
        for(ids,image)in frames{for i in ids{image.save(out.join(format!("wizard-{name}-{}.png",["leave","enter","rise-title","rise-cards","rise-settled"][i])))?;}}
        fs::write(
            out.join(format!("wizard-{name}.json")),
            serde_json::to_vec_pretty(&rows)?,
        )?;
        anyhow::ensure!(
            captured[0] && captured[1] && rows.last().unwrap()["phase"] == "Still",
            "{name}: missing painted transition"
        );
        anyhow::ensure!(
            rows.iter()
                .any(|s| s["phase"] == "Exit" && s["y"].as_f64().unwrap() * dir < -1.)
                && rows
                    .iter()
                    .any(|s| s["phase"] == "Enter" && s["y"].as_f64().unwrap() * dir > 1.),
            "{name}: incorrect depths"
        );
        if name=="next"{
            let r=&rows.last().unwrap()["rise"];for(key,ms)in [("row-1",0.),("row-2",80.),("row-3",160.),("row-4",240.),("card-1",160.),("card-2",230.),("card-3",300.)]{anyhow::ensure!(r[key]["delay"]==ms,"{key} delay: {}",r[key]);}
            anyhow::ensure!(picked&&captured[2..].iter().all(|x|*x),"missing staggered compositor frame: {captured:?}");
            anyhow::ensure!(h.update(cx,|a,_,cx|a.dialogs_host.read(cx).model.onboarding.as_ref().is_some_and(|m|m.flow.draft["usage"]=="local"))?,"moving card click missed");
            let ages=rows.iter().filter(|s|s["rise"]["row-4"]["class"].as_str().is_some_and(|c|c.contains("onb-cards"))).filter_map(|s|s["rise"]["row-3"]["age"].as_f64()).collect::<Vec<_>>();
            anyhow::ensure!(ages.windows(2).all(|a|a[1]>=a[0]),"selecting a usage card replayed its entrance");
        }
    }
    for(mode,pref)in [("reduced",MotionPreference::Reduced),("off",MotionPreference::Off)]{
        rt.app().update_settings(|s|s.motion_preference=pref)?;h.update(cx,|a,_,cx|a.open_onboarding(cx))?;
        cx.background_executor().timer(Duration::from_millis(200)).await;click(h,"onb-primary",cx)?;
        let mut samples=vec![];
        for _ in 0..7{let r=cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);rise_rows(cx.global::<twilight_ui::audit::NativeUiAudit>(),w)})?;samples.push(r);cx.background_executor().timer(Duration::from_millis(17)).await;}
        anyhow::ensure!(samples.iter().any(|r|r["card-3"].is_object()),"{mode}: missing usage options");
        anyhow::ensure!(samples.iter().flat_map(|r|r.as_object().unwrap().values()).all(|e|e["active"]==false&&e["y"]==0.&&e["scale"]==1.&&e["blur"]==0.),"{mode}: child animation was enabled");
        fs::write(out.join(format!("wizard-rise-{mode}.json")),serde_json::to_vec_pretty(&samples)?)?;
    }
    Ok(())
}

async fn digit_frames(h:H,out:&Path,cx:&mut AsyncApp)->anyhow::Result<()>{
    use twilight_pages::dialogs::onboarding::NumberCaptureTime;
    let clock=Instant::now();cx.update(|cx|{cx.set_global(NumberCaptureTime(clock));cx.set_global(SkyCaptureTime(8000.));});
    h.update(cx,|a,_,cx|a.open_onboarding(cx))?;cx.background_executor().timer(Duration::from_millis(450)).await;
    for (i,(dir,button,scene)) in [("next","onb-primary",twilight_core::onboarding::Scene::Usage),("back","onb-back",twilight_core::onboarding::Scene::Welcome)].into_iter().enumerate(){
        let start=clock+Duration::from_millis(i as u64*2000);
        cx.update(|cx|cx.set_global(NumberCaptureTime(start)));click(h,button,cx)?;
        let wait=Instant::now();loop{
            let at=h.update(cx,|a,_,cx|a.dialogs_host.read(cx).model.onboarding.as_ref().map(|v|v.flow.scene))?;
            if at==Some(scene){break}
            anyhow::ensure!(wait.elapsed()<Duration::from_secs(3),"button did not change scene");cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        let mut trace=vec![];
        for ms in [0,40,70,112,159,195,281,422,620,730]{
            let (mut n,img)=cx.update_window(h.into(),|_,w,cx|{
                cx.set_global(NumberCaptureTime(start+Duration::from_millis(ms)));w.refresh();w.draw(cx).clear(cx);
                let n:Value=serde_json::from_str(&cx.global::<twilight_ui::audit::NativeUiAudit>().values["welcome-number"])?;
                Ok::<_,anyhow::Error>((n,if [70,281,730].contains(&ms){Some(w.render_to_image()?)}else{None}))
            })??;
            n["ms"]=json!(ms);if let Some(img)=img{img.save(out.join(format!("digits-{dir}-{ms}.png")))?}trace.push(n);
        }
        fs::write(out.join(format!("digits-{dir}.json")),serde_json::to_vec_pretty(&trace)?)?;
    }
    Ok(())
}
