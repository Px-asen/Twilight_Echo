//! Standard PlayerBar against the original 20-state contract, using the actual
//! runtime, isolated SQLite and memory Bridge; all input stays in the hidden HWND.
use super::home_shortcuts_probe::{move_to, resize};
use super::*;
use appearance_controller::Event;
use gpui::point;
use serde_json::Value;
use twilight_core::{PlaybackOrderMode, playback::PlaybackTransportState};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

fn volume_subset() -> bool {
    std::env::var("TWILIGHT_GPUI_STANDARD_PLAYER_SUBSET").is_ok_and(|value| value == "volume")
}

fn should_capture(name: &str) -> bool {
    !volume_subset()
        || matches!(name, "volume-open" | "volume-unity")
        || name.starts_with("failure-")
}

fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |app, w, cx| {
        let rt = app.runtime.as_ref().unwrap();
        let playback = rt.app().playback().snapshot();
        let current = playback.window.as_ref().and_then(|q| q.current.as_ref());
        let shell = app.shell.read(cx);
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "bar":shell.model.playback,"layout":shell.model.player_bar_layout,
            "geometry":shell.resolve_geometry_with_theme(Some(cx.global::<ActiveThemeState>())).player_bar,
            "queueGeometry":shell.resolve_geometry_with_theme(Some(cx.global::<ActiveThemeState>())).queue_drawer_rect,
            "favorite":rt.observe_favorite(current),"playback":{
                "window":playback.window.as_ref().map(|window|json!({
                    "queue":window.queue,"current":window.current,"next":window.next
                })),"playMode":playback.play_mode,"clock":playback.clock,
                "volume":playback.volume,"sleepFadeGain":playback.sleep_fade_gain,
                "sleepTimer":playback.sleep_timer,"streamTitle":playback.stream_title
            },
            "playingPage":app.shared.lock().unwrap().playing_page_open,
            "queueOpen":shell.model.queue.open,"volumeOpen":shell.model.volume_drawer_open,
            "page":shell.model.active_page_id,
            "backend":rt.app().playback().native().unwrap().router.committed_config().output.as_str(),
            "marks":audit.elements.iter().filter(|(id,_)|id.starts_with("pb-")||id.starts_with("volume-")).collect::<std::collections::BTreeMap<_,_>>()})
    }).map_err(Into::into)
}

fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let pixels = cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .retain(|id, _| !id.starts_with("pb-") && !id.starts_with("volume-"));
        w.refresh();
        w.draw(cx).clear(cx);
        if !should_capture(name) {
            return Ok::<_, anyhow::Error>(Value::Null);
        }
        let rendered = w.render_to_image()?;
        rendered.save(out.join(format!("{name}.png")))?;
        let corner = rendered.get_pixel(43, 642).0;
        let above = rendered.get_pixel(43, 637).0;
        if name == "cover-destination" {
            anyhow::ensure!(
                (0..3).all(|c| corner[c].abs_diff(above[c]) <= 12),
                "standard tint painted over the rounded corner: {corner:?} / {above:?}"
            );
        }
        Ok::<_, anyhow::Error>(json!({"corner":corner,"above":above}))
    })??;
    let mut observation = state(h, cx)?;
    observation["name"] = json!(name);
    observation["pixels"] = pixels;
    anyhow::ensure!(
        observation["backend"] == "bridge-pcm",
        "physical audio route changed"
    );
    anyhow::ensure!(
        observation["marks"]["pb-cast-trigger"].is_null(),
        "standard bar added a cast button"
    );
    if should_capture(name) {
        fs::write(
            out.join(format!("{name}.json")),
            serde_json::to_vec_pretty(&observation)?,
        )?;
    }
    Ok(observation)
}

async fn tap(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    frame(h, cx).await
}
async fn wait_for(h: H, key: &str, expected: Value, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..24 {
        frame(h, cx).await?;
        if state(h, cx)?.pointer(key) == Some(&expected) {
            return Ok(());
        }
    }
    anyhow::bail!("{key} did not become {expected}: {}", state(h, cx)?)
}
async fn tone(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(
            &app.event_queue,
            AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                AppearanceSettingsCommand::SetThemeMode(value.into()),
            )),
        )
    })?;
    frame(h, cx).await?;
    frame(h, cx).await
}
pub(super) fn seek_input(h: H, ratio: f32, press: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-standard-seek"][0];
        let position = point(px(b[0] + b[2] * ratio), px(b[1] + b[3] * 0.5));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        if press {
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        } else {
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = async {
            if let Ok(value)=std::env::var("TWILIGHT_GPUI_STANDARD_PLAYER_SUBSET") {
                anyhow::ensure!(value=="volume","unknown standard-player subset: {value}");
            }
            rt.app().playback().set_play_mode(PlaybackOrderMode::Sequential)?;
            rt.app().playback().pause()?;
            rt.app().playback().set_volume(0.)?;
            rt.app().playback().seek(0.)?;
            resize(h,1264,727,cx).await?;
            h.update(cx,|app,_,cx| {
                app.set_active_tool(None,cx);
                if app.shell.read(cx).model.menu_open {push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu));}
            })?;
            frame(h,cx).await?;
            wait_for(h,"/favorite/available",json!(true),cx).await?;
            let initial = state(h,cx)?;
            anyhow::ensure!(initial["bar"]["track_id"]=="a1"&&initial["bar"]["duration_sec"]==183.);
            let mut records = Vec::new();
            for value in ["pureWhite","dark"] {
                tone(h,value,cx).await?; move_to(h,None,cx)?;frame(h,cx).await?;
                records.push(capture(h,&out,&format!("{value}-normal"),cx)?);
            }
            tone(h,"pureWhite",cx).await?;
            for width in [860,700,600] {
                resize(h,width,900,cx).await?;move_to(h,None,cx)?;frame(h,cx).await?;
                records.push(capture(h,&out,&format!("width-{width}"),cx)?);
            }
            tone(h,"dark",cx).await?;
            records.push(capture(h,&out,"dark-width-600",cx)?);
            tap(h,"pb-play-pause",cx).await?;wait_for(h,"/bar/is_playing",json!(true),cx).await?;
            tap(h,"pb-play-pause",cx).await?;wait_for(h,"/bar/is_playing",json!(false),cx).await?;
            tap(h,"pb-fav",cx).await?;wait_for(h,"/favorite/liked",json!(true),cx).await?;
            tap(h,"pb-fav",cx).await?;wait_for(h,"/favorite/liked",json!(false),cx).await?;
            tap(h,"pb-volume",cx).await?;
            records.push(capture(h,&out,"dark-width-600-volume",cx)?);
            tap(h,"pb-volume",cx).await?;
            seek_input(h,0.5,true,cx)?;seek_input(h,0.5,false,cx)?;frame(h,cx).await?;
            anyhow::ensure!((rt.app().playback().snapshot().clock.position-91.5).abs()<0.5,"narrow seek failed");
            rt.app().playback().seek(0.)?;
            resize(h,1264,727,cx).await?;tone(h,"pureWhite",cx).await?;
            move_to(h,Some("pb-play-pause"),cx)?;frame(h,cx).await?;
            records.push(capture(h,&out,"play-hover",cx)?);
            tap(h,"pb-play-pause",cx).await?;wait_for(h,"/bar/is_playing",json!(true),cx).await?;
            records.push(capture(h,&out,"playing",cx)?);
            tap(h,"pb-play-pause",cx).await?;wait_for(h,"/bar/is_playing",json!(false),cx).await?;
            rt.app().playback().seek(0.)?;frame(h,cx).await?;
            tap(h,"pb-fav",cx).await?;wait_for(h,"/favorite/liked",json!(true),cx).await?;
            records.push(capture(h,&out,"favorite-liked",cx)?);
            tap(h,"pb-mode",cx).await?;wait_for(h,"/bar/play_mode",json!("listLoop"),cx).await?;
            records.push(capture(h,&out,"list-loop",cx)?);
            tap(h,"pb-next",cx).await?;wait_for(h,"/bar/track_id",json!("a2"),cx).await?;
            rt.app().playback().pause()?;rt.app().playback().seek(0.)?;frame(h,cx).await?;
            records.push(capture(h,&out,"next-track",cx)?);
            tap(h,"pb-prev",cx).await?;wait_for(h,"/bar/track_id",json!("a1"),cx).await?;
            rt.app().playback().pause()?;rt.app().playback().seek(0.)?;frame(h,cx).await?;
            let previous=capture(h,&out,"previous-track",cx)?;
            anyhow::ensure!(previous["favorite"]["liked"]==true,"favorite was not persisted across occurrences");
            records.push(previous);
            tap(h,"pb-volume",cx).await?;
            records.push(capture(h,&out,"volume-open",cx)?);
            tap(h,"volume-unity-btn",cx).await?;wait_for(h,"/bar/volume",json!(1.),cx).await?;
            records.push(capture(h,&out,"volume-unity",cx)?);
            tap(h,"pb-volume",cx).await?;
            let before=rt.app().playback().snapshot().clock.position;
            seek_input(h,0.37,true,cx)?;frame(h,cx).await?;
            records.push(capture(h,&out,"seek-preview",cx)?);
            anyhow::ensure!((rt.app().playback().snapshot().clock.position-before).abs()<0.1,"seek committed before release");
            seek_input(h,0.37,false,cx)?;frame(h,cx).await?;
            let committed=capture(h,&out,"seek-committed",cx)?;
            anyhow::ensure!(committed["marks"]["pb-standard-track-visual"][0][3]==7.,"seek hover rail did not remain expanded after release");
            records.push(committed);
            anyhow::ensure!((rt.app().playback().snapshot().clock.position-67.71).abs()<0.5,"seek release did not reach preview");
            tap(h,"pb-queue",cx).await?;wait_for(h,"/queueOpen",json!(true),cx).await?;
            let queue=capture(h,&out,"queue-open",cx)?;
            anyhow::ensure!(queue["queueGeometry"]["x"]==766.,"queue does not align to the standard shell right inset");
            records.push(queue);
            tap(h,"pb-queue",cx).await?;
            tap(h,"pb-cover",cx).await?;wait_for(h,"/playingPage",json!(true),cx).await?;
            records.push(capture(h,&out,"cover-destination",cx)?);
            tap(h,"pb-cover",cx).await?;wait_for(h,"/playingPage",json!(false),cx).await?;
            // Unsupported provider identity retains its local offline URI. No plugin,
            // account, network request or installation is needed to test capability hiding.
            let current=rt.app().playback().snapshot().window.unwrap().current.unwrap();
            let local=twilight_core::twilight_db::library::get_track_by_id(rt.app().db(),"a1")?.unwrap();
            let item=twilight_core::twilight_db::queue::QueueInsertItem {track_id:"unavailable:a1".into(),snapshot_json:Some(json!({
                "id":"unavailable:a1","source":"unsupported","providerId":"unsupported","sourceTrackId":"a1",
                "streamUrl":local.portable_path,"title":"01 · Daybreak","artist":"Mira Chen","album":"Glass Hours","duration":183
            }).to_string())};
            rt.app().playback().load_tracks(&[item],0,PlaybackOrderMode::ListLoop,"standard contract",false)?;
            wait_for(h,"/favorite/available",json!(false),cx).await?;
            rt.app().playback().seek(67.71)?;frame(h,cx).await?;
            let unavailable=capture(h,&out,"favorite-unavailable",cx)?;
            anyhow::ensure!(unavailable["marks"]["pb-fav"].is_null());
            records.push(unavailable);
            anyhow::ensure!(rt.toggle_playing_favorite(current.entry_id).await.is_err(),"stale favorite occurrence accepted");
            anyhow::ensure!(rt.app().playback().snapshot().clock.state!=PlaybackTransportState::Playing);
            let exercised=records.len();
            records.retain(|record|should_capture(record["name"].as_str().unwrap()));
            let mut checks=json!({"stateCount":records.len(),"exercisedStates":exercised,"actualRuntimeFavorites":true,"favoriteSurvivesTrackSwitch":true,
                "narrowControls":true,"seekPreviewAndCommit":true,"queueAndCoverRoutes":true,"noStandardCastTrigger":true,
                "staleFavoriteRejected":true,"roundedCornerPixels":true,"releasedSeekHover":true,
                "queueRightInset":true});
            if volume_subset(){checks.as_object_mut().unwrap().remove("roundedCornerPixels");}
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"physicalAudio":false,
                "records":records,"checks":checks,"subset":if volume_subset(){Some("volume")}else{None},
                "source":"standard-player-20261129/reference-r4"}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err() {let _=capture(h,&out,"failure-standard-player",cx);}
        *done.lock().unwrap()=Some(result);
        cx.update(|cx|cx.quit());
    }).detach();
}
