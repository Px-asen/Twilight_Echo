//! Full native Focus controls against an isolated real Core, database and Bridge PCM.
use super::*;
use gpui::*;
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db as db;
type H = WindowHandle<TwilightDesktopApp>;

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.update_window(h.into(), |_, w, c| {
        c.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .clear();
        w.refresh();
        w.draw(c).clear(c);
    })?;
    Ok(h.update(c,|a,w,c|{let lp=a.local_pages.read(c);json!({"focus":lp.music_focus.as_ref().map(|p|p.read(c).frame.clone()),"focusVisible":lp.music_focus.as_ref().map(|p|p.read(c).visible),"libraryRows":lp.library_rows.as_ref().map(|p|p.total),"error":lp.music_focus.as_ref().map(|p|p.read(c).error.clone()),"legacy":lp.model.curation.legacy_focus_ast,"legacyTotal":lp.model.curation.focus_total,"rects":c.global::<twilight_ui::audit::NativeUiAudit>().elements,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]})})?)
}
async fn tick(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.background_executor()
        .timer(Duration::from_millis(60))
        .await;
    draw(h, c)
}
async fn wait(
    h: H,
    label: &str,
    ready: impl Fn(&Value) -> bool,
    c: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let start = Instant::now();
    loop {
        let s = tick(h, c).await?;
        anyhow::ensure!(
            s["error"].as_str().is_none_or(str::is_empty),
            "presenter: {}",
            s["error"]
        );
        if ready(&s) {
            return Ok(s);
        }
        anyhow::ensure!(start.elapsed() < Duration::from_secs(12), "{label}: {s}");
    }
}
async fn press(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, id, true, c).await
}
async fn pointer(h: H, id: &str, click: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..35 {
        let s = draw(h, c)?;
        let b = s["rects"][id][0]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(
            px((b[0].as_f64().unwrap() + b[2].as_f64().unwrap() / 2.) as f32),
            px((b[1].as_f64().unwrap() + b[3].as_f64().unwrap() / 2.) as f32),
        );
        let bottom = s["viewport"][1].as_f64().unwrap() as f32
            - if id.contains("-opt-") { 12. } else { 115. };
        let top = if id.contains("-opt-") { 42. } else { 65. };
        if p.y.as_f32() < top || p.y.as_f32() > bottom {
            c.update_window(h.into(), |_, w, c| {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(780.), px(400.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            px(if p.y.as_f32() < top { 260. } else { -260. }),
                        )),
                        ..Default::default()
                    }),
                    c,
                );
            })?;
            tick(h, c).await?;
            continue;
        }
        if !click {
            return Ok(());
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
        tick(h, c).await?;
        return Ok(());
    }
    anyhow::bail!("cannot reveal {id}")
}
async fn input(h: H, id: &str, value: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, id, c).await?;
    c.update_window(h.into(), |_, w, c| {
        let input = c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs
            .iter()
            .find_map(|(k, v)| k.ends_with(id).then(|| v.upgrade()).flatten())
            .ok_or_else(|| anyhow::anyhow!("input {id}"))?;
        input.update(c, |e, c| {
            let n = e.text_length_utf16(w, c).unwrap();
            e.focus_native_range(0..n, w, c);
            e.replace_text_in_range(Some(0..n), value, w, c);
        });
        Ok::<_, anyhow::Error>(())
    })??;
    tick(h, c).await?;
    Ok(())
}
async fn select(h: H, id: &str, index: usize, c: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, id, c).await?;
    press(h, &format!("{id}-opt-{index}"), c).await
}
fn shot(h: H, out: &Path, name: &str, c: &mut AsyncApp) -> anyhow::Result<Value> {
    let s = draw(h, c)?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(s)
}
fn id(s: &Value, path: &str) -> String {
    s["focus"]["state"]["draft"].pointer(path).unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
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
            rt.choose_metadata_setup(false).await?;
            rt.app().update_settings(|s|{s.watch_library=false;s.music_identification.new_imports=false;s.music_identification.history=false;})?;
            let runtime=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{runtime.initialize_async().await})).await??;
            c.update(|cx|{let session=cx.global::<SessionContext>().clone();session.publish_initialized_registry(cx);});
            let bytes=16000u32*120;let mut wave=Vec::from(&b"RIFF"[..]);wave.extend((bytes+36).to_le_bytes());wave.extend(b"WAVEfmt ");wave.extend(16u32.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(8000u32.to_le_bytes());wave.extend(16000u32.to_le_bytes());wave.extend(2u16.to_le_bytes());wave.extend(16u16.to_le_bytes());wave.extend(b"data");wave.extend(bytes.to_le_bytes());wave.resize(bytes as usize+44,0);
            let tracks=(0..24).map(|i|{let path=out.join(format!("focus-{i:02}.wav"));fs::write(&path,&wave).unwrap();db::library::TrackInput{id:format!("focus-{i:02}"),file_key:format!("focus-{i:02}"),source:"local".into(),title:format!("Focus {i:02}"),artist:"Mira Chen".into(),album:"Night currents".into(),file_path:path.to_string_lossy().into(),duration:120.,bits_per_sample:Some(16),sample_rate:Some(8000),codec:"wav".into(),..Default::default()}}).collect::<Vec<_>>();
            db::library::upsert_tracks(rt.app().db(),&tracks)?;while !db::local_catalog::backfill_batch(rt.app().db(),200)?.complete{}
            use db::focus_store::{FocusNode as N,FocusSourceFilter};
            let legacy=N::All{children:vec![N::Source{filter:FocusSourceFilter{provider:Some("local".into()),source_id:Some("focus-03".into()),..Default::default()}},N::Any{children:vec![N::Text{query:"Focus".into()},N::Not{child:Box::new(N::Rating{min_steps:None,max_steps:None})}]}]};
            let ast=serde_json::to_string(&legacy)?;
            twilight_core::focus::FocusService::new(rt.app().db().clone()).saved_save("legacy-exact","旧版 · 精确来源", "",&ast,0,false,None)?;
            h.update(c,|a,w,c|{a.navigate_to_page("allSongs",c);a.handle_local_action(LocalPagesAction::SetDetailSection(LibraryDetailSection::MusicFocus),c);crate::capture::present_motion_fixture(w,1264.,850.)})??;
            navigation_motion_probe::resize(h,1264.,850.,c).await?;
            let s=wait(h,"initial saved state",|s|s["focus"]["savedReady"]==true,c).await?;let root=id(&s,"/root");
            press(h,&format!("mf-{root}-add"),c).await?;
            let source=id(&draw(h,c)?,"/root/children/0");
            input(h,&format!("mf-{source}-format"),"wav",c).await?;
            input(h,&format!("mf-{source}-bitDepth.gte"),"16",c).await?;
            input(h,&format!("mf-{source}-sampleRate.gte"),"8000",c).await?;
            select(h,&format!("mf-{root}-addition"),12,c).await?;press(h,&format!("mf-{root}-add"),c).await?;
            let group=id(&draw(h,c)?,"/root/children/1");select(h,&format!("mf-{group}-addition"),10,c).await?;press(h,&format!("mf-{group}-add"),c).await?;
            let text=id(&draw(h,c)?,"/root/children/1/children/0");input(h,&format!("mf-{text}-text"),"Focus",c).await?;
            press(h,"mf-sort-add",c).await?;select(h,"mf-sort-direction-1",1,c).await?;
            input(h,"mf-name","夜间 WAV · 完整查询",c).await?;press(h,"mf-create",c).await?;
            wait(h,"saved",|s|s["focus"]["state"]["saved"]["total"]==1&&s["focus"]["savedReady"]==true,c).await?;
            press(h,"mf-saved-open-0",c).await?;
            let s=wait(h,"24 matching recordings",|s|s["focus"]["ready"]==true&&s["focus"]["state"]["page"]["total"]==24,c).await?;
            let saved_id=s["focus"]["state"]["selectedId"].clone();let query=s["focus"]["compiled"]["query"].clone();
            pointer(h,"mf-toggle",false,c).await?;shot(h,&out,"editor",c)?;
            press(h,"mf-results-next",c).await?;wait(h,"page two",|s|s["focus"]["ready"]==true&&s["focus"]["state"]["page"]["offset"]==20,c).await?;pointer(h,"mf-play-3",false,c).await?;shot(h,&out,"results-page-two",c)?;
            press(h,"mf-play-1",c).await?;
            wait(h,"committed playback",|s|s["focus"]["state"]["playNotice"].as_str().is_some_and(|v|v.contains("已播放 Focus")),c).await?;
            let playback=rt.app().playback().snapshot();anyhow::ensure!(playback.window.as_ref().is_some_and(|w|w.queue.total==24&&w.queue.index==21),"selected playback {playback:?}");rt.app().playback().pause()?;
            press(h,"mf-saved-refresh",c).await?;wait(h,"refresh saved",|s|s["focus"]["savedReady"]==true,c).await?;
            press(h,"mf-saved-rename-0",c).await?;input(h,"mf-rename-name","夜间 WAV · 已改名",c).await?;press(h,"mf-rename-save",c).await?;
            wait(h,"rename persisted",|s|s["focus"]["state"]["saved"]["items"][0]["name"]=="夜间 WAV · 已改名",c).await?;
            select(h,"mf-scope",1,c).await?;press(h,"mf-evaluate",c).await?;
            wait(h,"catalog query",|s|s["focus"]["ready"]==true&&s["focus"]["state"]["evaluated"]["scope"]=="catalog",c).await?;
            let queue_before=rt.app().playback().snapshot().window.map(|w|(w.queue.id,w.queue.total,w.queue.index));press(h,"mf-play",c).await?;anyhow::ensure!(rt.app().playback().snapshot().window.map(|w|(w.queue.id,w.queue.total,w.queue.index))==queue_before,"catalog changed queue");
            press(h,"mf-update",c).await?;wait(h,"update saved conditions",|s|s["focus"]["savedReady"]==true&&s["focus"]["state"]["saved"]["items"][0]["query"]["scope"]=="catalog",c).await?;
            press(h,"mf-saved-open-0",c).await?;wait(h,"reopen updated query",|s|s["focus"]["ready"]==true&&s["focus"]["state"]["evaluated"]["scope"]=="catalog",c).await?;
            press(h,"mf-scope",c).await?;shot(h,&out,"catalog",c)?;
            // Close the dropdown through the same selected option before resize.
            press(h,"mf-scope-opt-1",c).await?;
            navigation_motion_probe::resize(h,860.,850.,c).await?;press(h,"mf-entity",c).await?;press(h,"mf-entity-opt-0",c).await?;shot(h,&out,"narrow",c)?;
            navigation_motion_probe::resize(h,1264.,850.,c).await?;
            press(h,"mf-legacy-0",c).await?;wait(h,"legacy exact source",|s|s["legacy"].is_object()&&s["legacyTotal"]==1,c).await?;shot(h,&out,"legacy-exact",c)?;
            anyhow::ensure!(db::focus_store::list_presets(rt.app().db())?.iter().find(|p|p.id=="legacy-exact").unwrap().ast_json==ast,"legacy definition rewritten");
            press(h,"mf-legacy-new",c).await?;wait(h,"return to editor",|s|s["legacy"].is_null(),c).await?;
            h.update(c,|a,_,c|a.handle_local_action(LocalPagesAction::Curation(twilight_pages::local_pages::CurationAction::FocusLoadPreset(saved_id.as_str().unwrap().into())),c))?;
            wait(h,"saved preset entrypoint",|s|s["focus"]["state"]["selectedId"]==saved_id&&s["focus"]["ready"]==true,c).await?;
            h.update(c,|a,_,c|a.navigate_to_page("allSongs",c))?;
            wait(h,"library usable after leaving Focus",|s|s["focusVisible"]==false&&s["libraryRows"]==24,c).await?;
            h.update(c,|a,_,c|a.handle_local_action(LocalPagesAction::SetDetailSection(LibraryDetailSection::MusicFocus),c))?;
            wait(h,"Focus reopened",|s|s["focusVisible"]==true,c).await?;
            press(h,"mf-saved-refresh",c).await?;wait(h,"saved after return",|s|s["focus"]["savedReady"]==true,c).await?;
            press(h,"mf-saved-delete-0",c).await?;shot(h,&out,"delete-confirmation",c)?;press(h,"mf-delete-cancel",c).await?;
            anyhow::ensure!(db::focus_store::list_presets(rt.app().db())?.iter().any(|p|Some(p.id.as_str())==saved_id.as_str()),"delete cancel removed query");
            press(h,"mf-saved-delete-0",c).await?;press(h,"mf-delete-confirm",c).await?;wait(h,"confirmed delete",|s|s["focus"]["savedReady"]==true&&s["focus"]["state"]["saved"]["total"]==0,c).await?;
            anyhow::ensure!(!db::focus_store::list_presets(rt.app().db())?.iter().any(|p|Some(p.id.as_str())==saved_id.as_str()),"delete not persisted");
            press(h,"mf-legacy-0",c).await?;wait(h,"legacy reopen",|s|s["legacy"].is_object(),c).await?;press(h,"mf-legacy-delete",c).await?;
            wait(h,"legacy delete",|s|s["legacy"].is_null()&&s["focus"]["legacyPresets"]==json!([]),c).await?;
            anyhow::ensure!(db::focus_store::list_presets(rt.app().db())?.is_empty(),"legacy delete not persisted");
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"query":query,"savedId":saved_id,"selectedIndex":21,"total":24,"legacyExactAst":true,"legacyDelete":true,"catalogNoPlayback":true,"savedUpdateReopened":true,"deleteCancelledThenConfirmed":true,"presetEntrypointAndReturn":true,"input":"native pointer and text input on real controls"}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
