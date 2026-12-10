//! Captured events only: use the real rail/buttons and Windows media-button translator.
use super::super::lyrics_settings_probe::click;
use super::*;
use twilight_core::{
    PlaybackTransportState as T,
    twilight_bridge::{CastDeviceInfo, CastProtocol, RemoteHttpServerConfig, RemoteServerMode},
};
use twilight_win32::smtc::SmtcButton;
async fn wait(
    h: H,
    rt: &Arc<TwilightRuntime>,
    at: usize,
    state: T,
    pos: Option<f64>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..120 {
        frame(h, cx).await?;
        let s = rt.app().playback().snapshot();
        if s.window
            .as_ref()
            .is_some_and(|w| w.queue.index == at as i64)
            && s.clock.state == state
            && pos.is_none_or(|p| (s.clock.position - p).abs() < 0.35)
        {
            return Ok(());
        }
    }
    let s = rt.app().playback().snapshot();
    anyhow::bail!(
        "receiver did not confirm index={at}, {state:?} at {pos:?}: {:?} {:?}; error={:?}",
        s.window.as_ref().map(|w| w.queue.index),
        s.clock,
        rt.cast_transport_error()
    )
}
async fn dismiss_drawer(h:H,cx:&mut AsyncApp)->anyhow::Result<()>{
    // The floating drawer covers its trigger. Use the same outside click as a desktop user.
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;let position=gpui::point(px(510.),px(108.));let mut down=gpui::MouseDownEvent::default();down.position=position;down.button=gpui::MouseButton::Left;let mut up=gpui::MouseUpEvent::default();up.position=position;up.button=gpui::MouseButton::Left;w.dispatch_event(gpui::PlatformInput::MouseDown(down),cx);w.dispatch_event(gpui::PlatformInput::MouseUp(up),cx);Ok::<_,anyhow::Error>(())})??;
    for _ in 0..8{frame(h,cx).await?;if !h.update(cx,|a,_,cx|a.shell.read(cx).model.hifi.open)?{return Ok(())}}
    anyhow::bail!("drawer did not dismiss")
}
async fn capture(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let s = rt.app().playback().snapshot();
    for _ in 0..20 {
        frame(h, cx).await?;
        if h.update(cx, |a, _, cx| {
            let m = &a.shell.read(cx).model.playback;
            m.is_playing == (s.clock.state == T::Playing)
                && (m.position_sec - s.clock.position).abs() < 0.35
        })? {
            break;
        }
    }
    settle_pointer(h, cx).await?;
    let view=h.update(cx,|a,w,cx|{hidden(w)?;let m=&a.shell.read(cx).model.playback;anyhow::ensure!(m.is_playing==(s.clock.state==T::Playing)&&(m.position_sec-s.clock.position).abs()<0.35,"shell did not project the receiver clock");let receipt=json!({"title":m.title,"playing":m.is_playing,"position":m.position_sec,"duration":m.duration_sec});w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok::<_,anyhow::Error>(receipt)})??;
    let native = rt
        .app()
        .playback()
        .native()
        .unwrap()
        .engine
        .playback_info()?;
    anyhow::ensure!(
        native.state == twilight_core::tae::types::PlaybackState::Stopped,
        "unexpected native playback while receiver is selected"
    );
    Ok(
        json!({"step":name,"index":s.window.as_ref().unwrap().queue.index,"occurrence":s.window.as_ref().unwrap().current.as_ref().unwrap().entry_id,"ui":view,"managed":rt.app().playback().is_managed_cast(),"nativeStopped":true}),
    )
}
async fn button(rt: &Arc<TwilightRuntime>, key: SmtcButton) -> anyhow::Result<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    anyhow::ensure!(crate::desktop_session::submit_receiver_media_button(
        rt,
        &key,
        move |r| {
            let _ = tx.send(r);
        }
    ));
    rx.await??;
    Ok(())
}
async fn receiver(port: u16, route: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let r = cx.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
            s.write_all(
                format!("GET /qa/{route} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await?;
            let mut reply = String::new();
            s.read_to_string(&mut reply).await?;
            anyhow::ensure!(reply.starts_with("HTTP/1.1 200"));
            Ok::<_, anyhow::Error>(())
        })
    });
    r.await?
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let url = std::env::var("TWILIGHT_GPUI_CAST_RECEIVER")?;
    let port: u16 = url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|v| v.split('/').next())
        .ok_or_else(|| anyhow::anyhow!("loopback only"))?
        .parse()?;
    let r = rt.clone();
    let server = cx.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            r.start_remote_server(RemoteHttpServerConfig {
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                server_name: "Cast transport QA".into(),
                mode: RemoteServerMode::Full,
                tls: None,
                trust_store_path: None,
                static_root: None,
                initial_pin: Some("314159".into()),
            })
            .await
        })
    });
    server.await??;
    rt.set_loopback_cast_fixture(CastDeviceInfo {
        usn: "uuid:qa-cast".into(),
        friendly_name: "Studio Renderer".into(),
        manufacturer: "Twilight QA".into(),
        model_name: "Loopback".into(),
        location: url.clone(),
        av_transport_url: Some(url),
        rendering_control_url: None,
        last_seen_at_ms: 0,
        protocol: CastProtocol::Dlna,
        host: None,
        port: None,
    })?;
    let media = PathBuf::from(std::env::var_os("TWILIGHT_GPUI_CAST_TRACKS").unwrap());
    rt.app()
        .update_settings(|s| s.library_folders = vec![media.to_string_lossy().into()])?;
    let tracks=["晨光","远岸","归途"].iter().enumerate().map(|(n,title)|{let id=format!("transport-{}",n+1);let v=json!({"id":id,"source":"local","filePath":media.join(format!("{}.wav",n+1)),"title":title,"artist":"Loopback Studio","album":"接收器试音","duration":60});queue::QueueInsertItem{track_id:id,snapshot_json:Some(v.to_string())}}).collect::<Vec<_>>();
    let s = rt.app().playback().load_tracks(
        &tracks,
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "library",
        false,
    )?;
    h.update(cx, |a, _, cx| {
        a.project_playback(rt, &s, cx);
        a.sync_cast_deck_bridge(cx)
    })?;
    frame(h, cx).await?;
    click(h, "pb-hifi", cx)?;
    frame(h, cx).await?;
    click(h, "hifi-tab-tools", cx)?;
    super::cast_segment::reveal(h, "hifi-cast-device-0", cx).await?;
    click(h, "hifi-cast-device-0", cx)?;
    wait(h, rt, 0, T::Playing, Some(0.), cx).await?;
    dismiss_drawer(h,cx).await?;
    let mut rows = vec![capture(h, rt, out, "01-receiver-playing", cx).await?];
    let clearance=h.update(cx,|_,_,cx|{
        let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let clock=audit["pb-standard-total-time"][0];let button=audit["pb-cast-trigger"][0];
        let gap=button[0]-clock[0]-clock[2];
        anyhow::ensure!(gap>=0.,"receiver button covers total time: {clock:?} {button:?}");
        Ok::<_,anyhow::Error>(json!({"clock":clock,"button":button,"clearance":gap}))
    })??;
    click(h,"pb-cast-trigger",cx)?;frame(h,cx).await?;
    h.update(cx,|_,w,cx|{hidden(w)?;
        anyhow::ensure!(cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("cast-device-popover"),"Cast shortcut did not open");
        w.render_to_image()?.save(out.join("00-device-shortcut.png"))?;
        Ok::<_,anyhow::Error>(())
    })??;
    cx.update(|cx|{cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|a.elements.remove("cast-device-popover"));});
    super::super::lyrics_settings_probe::key(h,"space",cx)?;frame(h,cx).await?;
    anyhow::ensure!(!cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("cast-device-popover"))
        && rt.app().playback().snapshot().clock.state==T::Playing,"Space on Cast button did not dismiss or leaked to transport");
    fs::write(out.join("cast-button.json"),serde_json::to_vec_pretty(&clearance)?)?;
    click(h, "pb-standard-seek", cx)?;
    wait(h, rt, 0, T::Playing, Some(30.), cx).await?;
    click(h, "pb-play-pause", cx)?;
    wait(h, rt, 0, T::Paused, Some(30.), cx).await?;
    rows.push(capture(h, rt, out, "02-sought-paused", cx).await?);
    button(rt, SmtcButton::Play).await?;
    wait(h, rt, 0, T::Playing, Some(30.), cx).await?;
    click(h, "pb-next", cx)?;
    wait(h, rt, 1, T::Playing, Some(0.), cx).await?;
    rows.push(capture(h, rt, out, "03-bar-next", cx).await?);
    button(rt, SmtcButton::Previous).await?;
    wait(h, rt, 0, T::Playing, Some(0.), cx).await?;
    receiver(port, "finish", cx).await?;
    wait(h, rt, 1, T::Playing, Some(0.), cx).await?;
    rows.push(capture(h, rt, out, "04-natural-next", cx).await?);
    receiver(port, "early-stop", cx).await?;
    wait(h, rt, 1, T::Idle, Some(6.), cx).await?;
    rows.push(capture(h, rt, out, "05-early-stop", cx).await?);
    button(rt, SmtcButton::Play).await?;
    button(rt, SmtcButton::FastForward).await?;
    wait(h, rt, 1, T::Playing, Some(16.), cx).await?;
    click(h, "pb-hifi", cx)?;
    frame(h, cx).await?;
    super::cast_segment::reveal(h, "hifi-cast-stop", cx).await?;
    receiver(port, "position-12", cx).await?;
    click(h, "hifi-cast-stop", cx)?;
    wait(h, rt, 1, T::Paused, Some(12.), cx).await?;
    anyhow::ensure!(!rt.app().playback().is_managed_cast());
    rows.push(capture(h, rt, out, "06-local-paused", cx).await?);
    super::cast_segment::reveal(h, "hifi-cast-device-0", cx).await?;
    click(h, "hifi-cast-device-0", cx)?;
    wait(h, rt, 1, T::Playing, Some(12.), cx).await?;
    receiver(port, "lose-pause", cx).await?;
    anyhow::ensure!(button(rt, SmtcButton::Pause).await.is_err());
    wait(h, rt, 1, T::Idle, Some(12.), cx).await?;
    h.update(cx, |a, _, cx| a.sync_cast_deck_bridge(cx))?;
    rows.push(capture(h, rt, out, "07-command-rejected", cx).await?);
    super::cast_segment::reveal(h, "hifi-cast-stop", cx).await?;
    click(h, "hifi-cast-stop", cx)?;
    wait(h, rt, 1, T::Paused, Some(12.), cx).await?;
    anyhow::ensure!(!rt.app().playback().is_managed_cast());
    dismiss_drawer(h,cx).await?;
    frame(h, cx).await?;
    click(h, "pb-play-pause", cx)?;
    for _ in 0..50 {
        frame(h, cx).await?;
        if rt
            .app()
            .playback()
            .native()
            .unwrap()
            .engine
            .playback_info()?
            .state
            == twilight_core::tae::types::PlaybackState::Playing
        {
            break;
        }
    }
    let n = rt
        .app()
        .playback()
        .native()
        .unwrap()
        .engine
        .playback_info()?;
    anyhow::ensure!(
        n.state == twilight_core::tae::types::PlaybackState::Playing
            && n.source.ends_with("2.wav")
            && n.position >= 11.9
            && n.position < 18.,
        "wrong resumed file/position: {:?}, {} / {}",
        n.state,
        n.source,
        n.position
    );
    rt.app().playback().pause()?;
    fs::write(
        out.join("transport.json"),
        serde_json::to_vec_pretty(
            &json!({"states":rows,"resumedLocal":{"track":2,"seconds":n.position},"audioBackend":n.output_info.actual_backend,"transport":"loopback SOAP, hidden window, captured input and SMTC button translator"}),
        )?,
    )?;
    Ok(())
}
