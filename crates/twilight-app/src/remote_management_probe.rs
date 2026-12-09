//! Original protocol over a real paired TLS listener, then production desktop readback.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::{remote_acceptance::Client, twilight_db as db};
type H = WindowHandle<TwilightDesktopApp>;

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.update_window(h.into(), |_, w, c| {
        c.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .clear();
        w.refresh();
        w.draw(c).clear(c);
    })?;
    h.update(c, |a, _, c| {
        let s = a.shared.lock().unwrap();
        json!({"connections":s.settings_workspace.connections,"dsp":s.dsp_workspace,"zones":s.zones,
            "playlists":a.local_pages.read(c).model.playlists,"playlist":a.local_pages.read(c).model.selected_playlist,
            "playlistRows":a.local_pages.read(c).library_rows.as_ref().map(|r|r.total),
            "plugins":s.plugins.installed,"pending":a.event_queue.lock().unwrap().len(),
            "rects":c.global::<twilight_ui::audit::NativeUiAudit>().elements})
    })
    .map_err(Into::into)
}
async fn settle(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..15 {
        c.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        draw(h, c)?;
    }
    draw(h, c)
}
async fn wait_for(
    h: H,
    c: &mut AsyncApp,
    label: &str,
    ready: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    let started = Instant::now();
    let mut stable_frames = 0;
    loop {
        let state = draw(h, c)?;
        // Continuous playback/library projections can enqueue work every frame.
        // Acceptance is the requested domain state, not global queue idleness.
        if ready(&state) {
            stable_frames += 1;
            if stable_frames >= 2 {
                return Ok(state);
            }
        } else {
            stable_frames = 0;
        }
        anyhow::ensure!(
            started.elapsed() < Duration::from_secs(15),
            "desktop {label} did not settle: {state}"
        );
        c.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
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
async fn press(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        let s = draw(h, c)?;
        let b = s["rects"][id][0]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(
            px((b[0].as_f64().unwrap() + b[2].as_f64().unwrap() / 2.) as f32),
            px((b[1].as_f64().unwrap() + b[3].as_f64().unwrap() / 2.) as f32),
        );
        if p.y.as_f32() > 780. || p.y.as_f32() < 150. {
            c.update_window(h.into(), |_, w, c| {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(800.), px(480.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            px(if p.y.as_f32() > 780. { -280. } else { 280. }),
                        )),
                        ..Default::default()
                    }),
                    c,
                )
            })?;
            settle(h, c).await?;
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
async fn library(client: &mut Client, rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let q = json!({"version":1,"entity":"recording","where":{"all":[{"text":"远程验收"},{"source":{"provider":"local"}}]},"sort":[{"field":"title","direction":"asc"}]});
    let page = client.query("focus.query", json!({"query":q})).await?;
    anyhow::ensure!(page["total"] == 3, "focus {page}");
    let play = client
        .raw(
            "command",
            "focus.play",
            json!({"query":q,"token":page["token"],"sourceId":page["items"][2]["sourceId"]}),
        )
        .await?;
    anyhow::ensure!(play["ok"] == true, "native Focus playback: {play}");
    let receipt = client
        .query(
            "focus.play.status",
            json!({"requestId":play["requestId"],"epoch":play["epoch"]}),
        )
        .await?;
    anyhow::ensure!(
        receipt["status"] == "committed" && receipt["playback"] == "confirmed",
        "playback receipt {receipt}"
    );
    anyhow::ensure!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .is_some_and(|w| w.queue.index == 2),
        "native queue selected occurrence differs"
    );
    client.command("playback.pause", json!({})).await?;
    let id = &page["items"][0]["id"];
    let rating = client
        .query("ratings.detail", json!({"entityId":id}))
        .await?;
    let rated = client
        .command(
            "ratings.set",
            json!({"entityId":id,"token":rating["token"],"steps":8}),
        )
        .await?;
    anyhow::ensure!(rated["value"]["steps"] == 8);
    let tags = client.query("tags.list", json!({})).await?;
    let tag = client
        .command(
            "tags.create",
            json!({"name":"深夜聆听","tagsRevision":tags["token"]["tagsRevision"]}),
        )
        .await?;
    client.command("tags.member.set",json!({"tagId":tag["tag"]["id"],"entityId":id,"present":true,"membersRevision":tag["tag"]["membersRevision"]})).await?;
    let catalog = client.query("playlists.catalog", json!({})).await?;
    let list=client.command("playlists.edit",json!({"revision":catalog["revision"],"edit":{"kind":"create","name":"远程编辑 · 夜间歌单"}})).await?;
    let sources = db::catalog::sources(rt.app().db(), id.as_str().unwrap(), None, 0, 20)?;
    let added=client.command("playlists.addSources",json!({"id":list["id"],"revision":list["revision"],"catalogRevision":db::library::get_browse_revision(rt.app().db(),"catalog")?,"sourceIds":[sources.items[0].id]})).await?;
    let members = client
        .query(
            "playlists.members",
            json!({"id":list["id"],"revision":added["revision"]}),
        )
        .await?;
    anyhow::ensure!(members["total"] == 1);
    let page = client.query("focus.query", json!({"query":q})).await?;
    let saved=client.command("focus.saved.create",json!({"query":q,"name":"远程保存 · 本地夜曲","savedRevision":page["token"]["savedRevision"]})).await?;
    Ok(
        json!({"playlist":list,"members":members,"rating":rated,"tag":tag,"focus":saved,"focusPlayback":receipt}),
    )
}
async fn dsp(client: &mut Client, out: &Path) -> anyhow::Result<Value> {
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    let upload = client
        .upload(
            "zones.dsp",
            Some("local"),
            Some("correctionProfile"),
            "night.apo",
            b"Preamp: -4 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
        )
        .await?;
    let asset = client
        .command(
            "zones.dsp.upload.commit",
            json!({"zoneId":"local","uploadId":upload,"revision":page["revision"]}),
        )
        .await?;
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    client.command("zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"createScene","name":"远程创建 · 夜间校正"}})).await?;
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    let scene = page["scenes"]
        .as_array()
        .and_then(|scenes| scenes.iter().find(|s| s["name"] == "远程创建 · 夜间校正"))
        .ok_or_else(|| anyhow::anyhow!("created DSP scene missing"))?["id"]
        .clone();
    client.command("zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"bindCorrection","sceneId":scene,"assetId":asset["id"]}})).await?;
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    client.command("zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"applyScene","sceneId":scene,"confirmDsdPcmFallback":false}})).await?;
    let state = client.query("audio.dsp", json!({})).await?;
    anyhow::ensure!(state["processing"]["eqPreamp"] == -4., "DSP {state}");
    let original =
        std::fs::read(".cache/current-migration-20261206/dsp-interoperability/original.tedsp")?;
    let upload = client
        .upload(
            "zones.dsp",
            Some("local"),
            Some("profile"),
            "original.tedsp",
            &original,
        )
        .await?;
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    let preview = client
        .command(
            "zones.dsp.profile.preview",
            json!({"zoneId":"local","revision":page["revision"],"uploadId":upload}),
        )
        .await?;
    anyhow::ensure!(
        preview["issues"] == json!([]),
        "original profile: {preview}"
    );
    let imported=client.command("zones.dsp.profile.import",json!({"zoneId":"local","revision":page["revision"],"uploadId":upload,"previewId":preview["previewId"]})).await?;
    anyhow::ensure!(
        imported["sceneIds"]
            .as_array()
            .is_some_and(|ids| ids.len() == 1)
    );
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await?;
    let download = client
        .command(
            "zones.dsp.profile.export",
            json!({"zoneId":"local","revision":page["revision"],"name":"GPUI roundtrip"}),
        )
        .await?;
    let bytes = client.download_profile("local", &download).await?;
    fs::write(out.join("gpui-roundtrip.tedsp"), bytes)?;
    client
        .command(
            "zones.dsp.profile.release",
            json!({"zoneId":"local","downloadId":download["downloadId"]}),
        )
        .await?;
    Ok(
        json!({"asset":asset,"scene":scene,"state":state,"originalPreview":preview,"imported":imported,"exported":download}),
    )
}
async fn install_plugin(client: &mut Client, version: &str) -> anyhow::Result<Value> {
    let upload = client
        .upload(
            "plugins.management",
            None,
            None,
            "acceptance.tep",
            &Client::fixture_plugin_version(version)?,
        )
        .await?;
    let preview = client
        .command("plugins.management.preview", json!({"uploadId":upload}))
        .await?;
    anyhow::ensure!(preview["issues"] == json!([]), "preview {preview}");
    let installed = client
        .command(
            "plugins.management.install",
            json!({"previewId":preview["previewId"]}),
        )
        .await?;
    Ok(installed)
}
async fn plugin_state(client: &mut Client) -> anyhow::Result<Value> {
    let list = client.query("plugins.management.list", json!({})).await?;
    let p = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "com.example.remote-acceptance")
        .ok_or_else(|| anyhow::anyhow!("installed plugin missing"))?;
    Ok(p.clone())
}
async fn edit_plugin(client: &mut Client, action: &str) -> anyhow::Result<()> {
    let p = plugin_state(client).await?;
    client
        .command(
            "plugins.management.edit",
            json!({"id":p["id"],"token":p["token"],"action":action}),
        )
        .await?;
    Ok(())
}
async fn plugins(client: &mut Client) -> anyhow::Result<Value> {
    let initial = install_plugin(client, "1.0.0").await?;
    anyhow::ensure!(
        initial["enabled"] == false,
        "new plugin must begin disabled"
    );
    edit_plugin(client, "enable").await?;
    let upgraded = install_plugin(client, "1.1.0").await?;
    anyhow::ensure!(
        upgraded["version"] == "1.1.0" && upgraded["enabled"] == true,
        "upgrade must retain enabled state"
    );
    edit_plugin(client, "disable").await?;
    anyhow::ensure!(
        plugin_state(client).await?["enabled"] == false,
        "disable did not persist"
    );
    edit_plugin(client, "uninstall").await?;
    let removed = client.query("plugins.management.list", json!({})).await?;
    anyhow::ensure!(
        removed["items"].as_array().is_some_and(|items| items
            .iter()
            .all(|p| p["id"] != "com.example.remote-acceptance")),
        "uninstall did not persist"
    );
    install_plugin(client, "1.1.0").await?;
    edit_plugin(client, "enable").await?;
    Ok(
        json!({"installed":plugin_state(client).await?,"upgradePreservedEnabled":true,"disableConfirmed":true,"uninstallConfirmed":true}),
    )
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
            // Match desktop startup before relying on automatic plugin hydration.
            // This isolated window has no DesktopSession worker to initialize the registry.
            let runtime=rt.clone();
            c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{runtime.initialize_async().await})).await??;
            c.update(|cx|{
                let session=cx.global::<SessionContext>().clone();
                session.publish_initialized_registry(cx);
            });
            let pcm_bytes=120*16000u32;
            let mut wave=Vec::new();wave.extend(b"RIFF");wave.extend((pcm_bytes+36).to_le_bytes());wave.extend(b"WAVEfmt ");wave.extend(16u32.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(1u16.to_le_bytes());wave.extend(8000u32.to_le_bytes());wave.extend(16000u32.to_le_bytes());wave.extend(2u16.to_le_bytes());wave.extend(16u16.to_le_bytes());wave.extend(b"data");wave.extend(pcm_bytes.to_le_bytes());wave.resize(pcm_bytes as usize+44,0);
            for i in 0..3{fs::write(out.join(format!("track-{i}.wav")),&wave)?;}
            db::library::upsert_tracks(rt.app().db(),&(0..3).map(|i|db::library::TrackInput{id:format!("remote-{i}"),file_key:format!("remote-{i}"),source:"local".into(),title:format!("远程验收 · 夜曲 {}",i+1),artist:"Mira Chen".into(),album:"夜色回声".into(),duration:120.,file_path:out.join(format!("track-{i}.wav")).to_string_lossy().into(),..Default::default()}).collect::<Vec<_>>())?;
            while !db::local_catalog::backfill_batch(rt.app().db(),200)?.complete{}
            let r=rt.clone();let client=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{Client::connect(&r).await})).await??;
            let client=Arc::new(tokio::sync::Mutex::new(client));
            h.update(c,|a,w,c|{
                a.refresh_settings_projection();a.set_active_tool(Some(TitleBarTool::Settings),c);
                {let mut s=a.shared.lock().unwrap();s.settings_workspace.active_section=SettingsSectionKey::Connections;s.settings_workspace.active_anchor=Some("external-connections".into());s.settings_workspace.anchor_revision+=1;}
                a.handle_settings_domain_event(settings_controller::Event::Connections(twilight_ui::workspaces::settings_workspace::ConnectionsSettingsCommand::ToggleExternalConnections(true)),w,c);
                crate::capture::present_motion_fixture(w,1264.,850.)
            })??;
            navigation_motion_probe::resize(h,1264.,850.,c).await?;settle(h,c).await?;
            anyhow::ensure!(!rt.app().settings().snapshot().remote_plugin_management);
            press(h,"settings-workspace-remote-plugins-sw",c).await?;settle(h,c).await?;
            anyhow::ensure!(rt.app().settings().snapshot().remote_plugin_management,"permission toggle did not persist");
            shot(h,&out,"permission",c)?;
            let r=rt.clone();let cl=client.clone();let library=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{library(&mut *cl.lock().await,&r).await})).await??;
            h.update(c,|a,_,c|{a.set_active_tool(None,c);a.navigate_to_page("playlists",c);})?;
            wait_for(h,c,"playlist shelf",|state|state["playlists"].as_array().is_some_and(|rows|rows.iter().any(|p|p["id"]==library["playlist"]["id"]))).await?;
            shot(h,&out,"remote-playlist",c)?;
            press(h,&format!("pl-card-{}",library["playlist"]["id"].as_str().unwrap()),c).await?;
            wait_for(h,c,"playlist members",|state|state["playlist"]["id"]==library["playlist"]["id"]&&state["playlistRows"]==1).await?;
            shot(h,&out,"remote-playlist-members",c)?;
            let cl=client.clone();let output=out.clone();let dsp=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{dsp(&mut *cl.lock().await,&output).await})).await??;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Dsp),c))?;
            wait_for(h,c,"DSP",|state|state["dsp"]["eq_preamp_db"]==-4.||state["dsp"]["eqPreampDb"]==-4.).await?;
            shot(h,&out,"remote-dsp",c)?;
            let cl=client.clone();let plugins=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{plugins(&mut *cl.lock().await).await})).await??;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Plugins),c))?;
            wait_for(h,c,"plugin",|state|state["plugins"].as_array().is_some_and(|items|items.iter().any(|p|p["id"]=="com.example.remote-acceptance"&&p["enabled"]==true))).await?;
            shot(h,&out,"remote-plugin",c)?;
            let cl=client.clone();let r=rt.clone();let zones=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{twilight_core::remote_zones_acceptance::run(&r,&mut *cl.lock().await).await})).await??;
            h.update(c,|a,_,c|{a.set_active_tool(None,c);a.navigate_to_page("zones",c);})?;
            wait_for(h,c,"zones",|state|state["zones"]["ready"]==true&&state["zones"]["busy"]==false&&state["zones"]["syncGroups"].as_array().is_some_and(|groups|groups.iter().any(|g|g["id"]==zones["groupId"]&&g["playing"]==false&&g["members"].as_array().is_some_and(|m|m.len()==2)))).await?;
            shot(h,&out,"remote-zones",c)?;
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"transport":"fingerprint-pinned TLS + approval-v2 + original Core envelopes","permissionViaPointer":true,"library":library,"dsp":dsp,"plugins":plugins,"zones":zones}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
        let r=rt.clone();let _=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{r.set_desktop_remote_enabled(false).await})).await;
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
