//! Source health workflow through the actual staging window and metadata owner.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::library::{self, TrackInput};
type H = WindowHandle<TwilightDesktopApp>;

async fn install_offline_provider(
    rt: Arc<TwilightRuntime>,
    out: &Path,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    // The UI exercises real queued work, but completion must not depend on a
    // public service's rate limit. This SDK provider returns an explicit empty
    // result through the same plugin host used by installed providers.
    let directory = out.join("metadata-provider");
    fs::create_dir(&directory)?;
    fs::write(
        directory.join("plugin.json"),
        json!({
            "id":"com.example.healthfixture", "name":"Health acceptance provider",
            "version":"1.0.0", "description":"Offline no-match metadata fixture",
            "author":"Twilight Echo tests", "license":"MIT", "type":["provider"],
            "main":"index.js", "engines":{"twilightEcho":">=0.20.0"},
            "apiVersion":4, "permissions":["network"]
        })
        .to_string(),
    )?;
    fs::write(
        directory.join("index.js"),
        r#"
module.exports = {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: 'healthfixture', name: 'Offline health fixture', capabilities: ['search'],
      async searchArtists() { return { items: [], total: 0 }; },
      async searchAlbums() { return { items: [], total: 0 }; }
    });
  }
};
"#,
    )?;
    c.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            rt.install_dev_directory_confirmed(&directory, true).await?;
            let policy = rt.requested_metadata_policy().await?;
            let options = policy["options"]
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("missing metadata sources"))?;
            anyhow::ensure!(
                options
                    .iter()
                    .any(|p| p["provider"] == "platform.healthfixture" && p["available"] == true),
                "offline provider was not registered: {policy}"
            );
            anyhow::ensure!(
                options
                    .iter()
                    .filter(|p| p["provider"] != "platform.healthfixture")
                    .all(|p| p["available"] == false),
                "health acceptance requires public metadata services disabled: {policy}"
            );
            Ok::<_, anyhow::Error>(())
        })
    })
    .await??;
    Ok(())
}

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.update_window(h.into(), |_, w, c| {
        c.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .clear();
        w.refresh();
        w.draw(c).clear(c);
    })?;
    h.update(c,|a,w,c|{let host=a.dialogs_host.read(c);let panel=host.library_health.as_ref().map(|v|v.read(c).observed());
        let ui=c.global::<twilight_ui::audit::NativeUiAudit>();json!({"panel":panel,"dialog":host.model.active_dialog,"section":host.model.maintenance.active_section,"tags":host.model.file_tags,"motion":ui.values.get("dialog-motion").and_then(|v|serde_json::from_str::<Value>(v).ok()),
            "pending":a.event_queue.lock().unwrap().len(),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"rects":ui.elements})}).map_err(Into::into)
}
async fn ready(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..240 {
        c.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        let s = draw(h, c)?;
        if s["pending"] == 0
            && s["panel"]["busy"] == false
            && s["panel"]["detailBusy"] == false
            && !(s["panel"]["records"] == true && s["panel"]["archive"]["loading"] == true)
            && !(s["panel"]["coverage"] == true
                && !s["panel"]["snapshot"]["report"].is_null()
                && s["panel"]["page"].is_null())
            && !matches!(
                s["panel"]["snapshot"]["phase"].as_str(),
                Some("scanning" | "repairing")
            )
        {
            c.background_executor()
                .timer(Duration::from_millis(35))
                .await;
            return draw(h, c);
        }
    }
    anyhow::bail!("health did not settle: {}", draw(h, c)?)
}
async fn saved(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..100 {
        let s = ready(h, c).await?;
        if s["panel"]["draft"].is_null() {
            return Ok(s);
        }
        anyhow::ensure!(s["panel"]["detailError"] == "", "save failed {s}");
    }
    anyhow::bail!("save did not finish")
}
async fn press(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..35 {
        let state = draw(h, c)?;
        let b = state["rects"][id][0]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(
            px((b[0].as_f64().unwrap() + b[2].as_f64().unwrap() / 2.) as f32),
            px((b[1].as_f64().unwrap() + b[3].as_f64().unwrap() / 2.) as f32),
        );
        let height = state["viewport"][1].as_f64().unwrap() as f32;
        let scroll = &state["panel"]["scrollBounds"];
        let minimum = if id.starts_with("health-") {
            scroll[1].as_f64().unwrap_or(145.) as f32 + 2.
        } else {
            40.
        };
        let maximum = if id.starts_with("health-") {
            minimum + scroll[3].as_f64().unwrap_or((height - 145.) as f64) as f32 - 4.
        } else {
            height - 35.
        };
        if p.y.as_f32() < minimum || p.y.as_f32() > maximum {
            c.update_window(h.into(), |_, w, c| {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(550.), px(height / 2.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            px(if p.y.as_f32() < minimum { 420. } else { -420. }),
                        )),
                        ..Default::default()
                    }),
                    c,
                )
            })?;
            c.background_executor()
                .timer(Duration::from_millis(25))
                .await;
            continue;
        }
        c.update_window(h.into(), |_, w, c| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        })?;
        return Ok(());
    }
    anyhow::bail!("cannot reveal {id}")
}
fn text(h: H, value: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, c| {
        let input = c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs
            .iter()
            .find_map(|(k, v)| {
                k.ends_with("health-intro-input")
                    .then(|| v.upgrade())
                    .flatten()
            })
            .ok_or_else(|| anyhow::anyhow!("intro missing"))?;
        input.update(c, |e, c| {
            let n = e.text_length_utf16(w, c).unwrap();
            e.focus_native_range(0..n, w, c);
            e.replace_text_in_range(Some(0..n), value, w, c);
        });
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn shot(h: H, out: &Path, name: &str, c: &mut AsyncApp) -> anyhow::Result<Value> {
    let state = draw(h, c)?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(state)
}
fn top(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, c| {
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(550.), px(400.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(10000.))),
                ..Default::default()
            }),
            c,
        )
    })?;
    Ok(())
}
async fn motion(h: H, out: &Path, name: &str, c: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let started = Instant::now();
    let mut frames = Vec::new();
    let mut captured = false;
    loop {
        let state = draw(h, c)?;
        let mut pose = state["motion"].clone();
        pose["ms"] = json!(started.elapsed().as_millis());
        if !captured && pose["moving"] == true {
            shot(h, out, &format!("{name}-moving"), c)?;
            captured = true;
        }
        frames.push(pose);
        let settled = frames
            .last()
            .is_some_and(|p| p["moving"] == false && (p["id"].is_null() || p["pose"][0] == 1.));
        if started.elapsed() >= Duration::from_millis(450) && settled {
            break;
        }
        anyhow::ensure!(
            started.elapsed() < Duration::from_secs(8),
            "health dialog motion did not settle"
        );
        c.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    shot(h, out, &format!("{name}-settled"), c)?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&frames)?,
    )?;
    Ok(frames)
}
pub fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|c|{
    let result=async{
        // This fixture exercises manual curation after the first-import choice.
        // Catalog backfill now creates real entities, so settle that choice just
        // as the other library fixtures do before opening the management menu.
        rt.choose_metadata_setup(false).await?;
        rt.app().update_settings(|s|{s.watch_library=false;s.music_identification.new_imports=false;s.music_identification.history=false;s.motion_preference=twilight_core::MotionPreference::Full;})?;
        install_offline_provider(rt.clone(), &out, c).await?;
        let mut wave=Vec::new();wave.extend(b"RIFF");wave.extend(16036u32.to_le_bytes());wave.extend(b"WAVEfmt ");wave.extend(16u32.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(8000u32.to_le_bytes());wave.extend(16000u32.to_le_bytes());wave.extend(2u16.to_le_bytes());wave.extend(16u16.to_le_bytes());wave.extend(b"data");wave.extend(16000u32.to_le_bytes());wave.resize(16044,0);
        for i in 0..35{fs::write(out.join(format!("health-{i}.wav")),&wave)?;}
        let rows=(0..35).map(|i|TrackInput{id:format!("health-proof-{i:02}"),file_key:format!("health-proof-{i:02}"),source:"local".into(),title:format!("健康页验收 {i:02}"),artist:"Mira Chen".into(),album:"A quiet room".into(),file_path:out.join(format!("health-{i}.wav")).to_string_lossy().into(),duration:120.,..Default::default()}).collect::<Vec<_>>();
        library::upsert_tracks(rt.app().db(),&rows)?;
        while !twilight_core::twilight_db::local_catalog::backfill_batch(rt.app().db(),200)?.complete {}
        for _ in 0..160{if matches!(rt.app().catalog_index_status(),twilight_core::catalog_index::CatalogIndexStatus::Ready){break}c.background_executor().timer(Duration::from_millis(30)).await;}
        h.update(c,|a,w,c|{a.refresh_library(c);a.navigate_page_root("allSongs",false,c);crate::capture::present_motion_fixture(w,1264.,850.)})??;
        navigation_motion_probe::resize(h,1264.,850.,c).await?;
        c.background_executor().timer(Duration::from_millis(500)).await;draw(h,c)?;
        press(h,"catalog-tools-trigger",c).await?;c.background_executor().timer(Duration::from_millis(120)).await;
        press(h,"catalog-tools-音乐库整理",c).await?;let enter=motion(h,&out,"full-enter",c).await?;let initial=ready(h,c).await?;
        anyhow::ensure!(enter.iter().any(|p|p["moving"]==true)&&enter.last().unwrap()["pose"][0]==1.,"health dialog entrance did not animate {enter:?}");
        anyhow::ensure!(initial["section"]=="health");
        anyhow::ensure!(initial["panel"]["coverage"]==false&&initial["panel"]["snapshot"]["phase"]=="idle","unexpected initial state {initial}");
        shot(h,&out,"initial",c)?;
        press(h,"health-coverage",c).await?;let state=ready(h,c).await?;
        anyhow::ensure!(state["panel"]["snapshot"]["phase"]=="ready"&&state["panel"]["error"]=="","scan failed {state}");
        anyhow::ensure!(state["panel"]["snapshot"]["report"]["totals"]["tracks"].as_u64().unwrap_or(0)>=35);
        shot(h,&out,"coverage",c)?;
        press(h,"health-coverage",c).await?;ready(h,c).await?;anyhow::ensure!(draw(h,c)?["panel"]["coverage"]==false);
        press(h,"health-coverage",c).await?;ready(h,c).await?;
        press(h,"health-metric-track_cover",c).await?;let cover=ready(h,c).await?;
        anyhow::ensure!(cover["panel"]["page"]["total"].as_u64().unwrap_or(0)>=35&&cover["panel"]["page"]["items"].as_array().unwrap().len()==20);
        shot(h,&out,"cover-page-1",c)?;press(h,"health-next",c).await?;let page2=ready(h,c).await?;
        anyhow::ensure!(page2["panel"]["offset"]==20);shot(h,&out,"cover-page-2",c)?;
        press(h,"health-tags-0",c).await?;
        for _ in 0..100{let s=draw(h,c)?;if s["tags"]["selection_ready"]==true||s["tags"]["selectionReady"]==true{break}c.background_executor().timer(Duration::from_millis(30)).await;}
        let tags=shot(h,&out,"tags",c)?;anyhow::ensure!(tags["tags"]["error"]==""&&!tags["tags"].is_null(),"tag entry failed {tags}");
        press(h,"file-tags-close",c).await?;ready(h,c).await?;anyhow::ensure!(draw(h,c)?["panel"]["offset"]==20);shot(h,&out,"tags-return",c)?;
        press(h,"health-metric-artist_intro",c).await?;let artists=ready(h,c).await?;
        anyhow::ensure!(artists["panel"]["page"]["total"].as_u64().unwrap_or(0)>0,"missing artist check");
        press(h,"health-inspect-0",c).await?;ready(h,c).await?;shot(h,&out,"detail",c)?;
        press(h,"health-edit-intro",c).await?;ready(h,c).await?;text(h,"R133 手动介绍：夜色里的声音。",c)?;shot(h,&out,"edit",c)?;
        press(h,"health-save",c).await?;saved(h,c).await?;
        let saved_state=shot(h,&out,"saved",c)?;anyhow::ensure!(saved_state["panel"]["detail"]["introduction"]["value"]=="R133 手动介绍：夜色里的声音。","save failed {saved_state}");
        let detail_width=saved_state["rects"]["health-detail"][0][2].as_f64().unwrap();
        let content_width=saved_state["panel"]["scrollBounds"][2].as_f64().unwrap()-4.;
        anyhow::ensure!((detail_width-content_width).abs()<1.,"health detail must fill the content width: {detail_width} != {content_width}");
        let entity=saved_state["panel"]["detail"]["entityId"].as_str().unwrap().to_owned();
        press(h,"health-hide-intro",c).await?;shot(h,&out,"hide-confirm",c)?;press(h,"health-save",c).await?;saved(h,c).await?;
        anyhow::ensure!(draw(h,c)?["panel"]["detail"]["override"]["mode"]=="clear");
        press(h,"health-reset-intro",c).await?;press(h,"health-save",c).await?;saved(h,c).await?;
        anyhow::ensure!(draw(h,c)?["panel"]["detail"]["override"].is_null());
        top(h,c)?;ready(h,c).await?;press(h,"health-complete",c).await?;let completed=ready(h,c).await?;
        let repair=&completed["panel"]["snapshot"]["repair"];
        anyhow::ensure!(repair["stage"]=="completed"&&repair["jobs"].as_u64().unwrap_or(0)>0&&repair["errors"]==0,"completion {completed}");
        anyhow::ensure!(completed["panel"]["snapshot"]["report"]["metrics"]["artist_intro"]["present"]==0,"no-match provider must not claim biography coverage");shot(h,&out,"completed",c)?;
        press(h,"health-records",c).await?;ready(h,c).await?;shot(h,&out,"records",c)?;
        navigation_motion_probe::resize(h,620.,850.,c).await?;top(h,c)?;ready(h,c).await?;shot(h,&out,"narrow",c)?;
        navigation_motion_probe::resize(h,1264.,850.,c).await?;
        press(h,"library-inbox-tab-files",c).await?;c.background_executor().timer(Duration::from_millis(120)).await;
        anyhow::ensure!(draw(h,c)?["panel"].is_null());
        press(h,"library-inbox-tab-health",c).await?;let returned=ready(h,c).await?;
        anyhow::ensure!(returned["panel"]["coverage"]==false&&returned["panel"]["records"]==false&&returned["panel"]["category"]==""&&!returned["panel"]["snapshot"]["report"].is_null());
        shot(h,&out,"tab-return",c)?;
        press(h,"library-inbox-close",c).await?;let leave=motion(h,&out,"full-leave",c).await?;
        anyhow::ensure!(leave.iter().any(|p|p["moving"]==true)&&leave.last().unwrap()["id"].is_null());
        for(name,pref)in[("reduced",twilight_core::MotionPreference::Reduced),("off",twilight_core::MotionPreference::Off)]{
            rt.app().update_settings(|s|s.motion_preference=pref)?;h.update(c,|a,_,c|a.sync_shell_chrome(c))?;
            press(h,"catalog-tools-trigger",c).await?;c.background_executor().timer(Duration::from_millis(100)).await;
            press(h,"catalog-tools-音乐库整理",c).await?;let frames=motion(h,&out,&format!("{name}-enter"),c).await?;
            anyhow::ensure!(frames.iter().filter(|p|p["open"]==true).all(|p|p["pose"][1]==1.));
            if name=="off"{anyhow::ensure!(frames.iter().all(|p|p["moving"]!=true));}
            ready(h,c).await?;press(h,"library-inbox-close",c).await?;let frames=motion(h,&out,&format!("{name}-leave"),c).await?;
            anyhow::ensure!(frames.last().unwrap()["id"].is_null());
        }
        let rt2=rt.clone();let readback=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{rt2.library_health("detail",json!({"entityId":entity,"language":"zh-Hans"})).await})).await??;
        fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"initial":initial["panel"],"coverage":state["panel"],"saved":saved_state["panel"],"completed":completed["panel"],"readback":readback,"tagEntryAndReturn":true}))?)?;
        Ok::<_,anyhow::Error>(())
    }.await;
    if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
    let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
}).detach();
}
