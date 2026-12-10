use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::PlaybackOrderMode;
type H = WindowHandle<TwilightDesktopApp>;
pub(crate) struct HiddenLyricsCompanion;
impl gpui::Global for HiddenLyricsCompanion {}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();w.refresh();w.simulate_next_frame(cx);let _=w.draw(cx);Ok::<_,anyhow::Error>(())})??;
    let state=h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let sh=v.shell.read(cx);let app=v.runtime.as_ref().unwrap().app();let clock=app.playback().snapshot();
        let now=clock.window.as_ref().and_then(|w|w.current.as_ref());
        let bounds=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(s,_)|s.starts_with("pb-")).map(|(k,v)|(k.clone(),v.clone())).collect::<std::collections::BTreeMap<_,_>>();
        let local=v.local_pages.read(cx);let (playing_page,detail_titles)={let shared=v.shared.lock().unwrap();(shared.playing_page_open,shared.streaming.search_tracks.iter().map(|r|r.title.clone()).collect::<Vec<_>>())};
        Ok::<_,anyhow::Error>(json!({"hidden":true,"detail":v.search_detail.as_ref().map(|d|&d.item),"detailTracks":detail_titles,"page":sh.model.active_page_id,"playingPage":playing_page,"artistSection":format!("{:?}",local.model.detail_section),"artist":local.model.selected_artist.as_ref().map(|a|&a.name),"settings":app.settings().snapshot().player_bar,"layout":sh.model.player_bar_layout,"transport":clock.clock.state,"occurrence":now.map(|e|&e.entry_id),"favorite":v.runtime.as_ref().unwrap().observe_favorite(now),"bar":sh.model.playback,"desktopLyrics":app.settings().snapshot().desktop_lyrics,"bounds":bounds,"backend":app.playback().native().unwrap().router.committed_config().output.as_str()}))
    })??;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(state)
}
async fn tap(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    frame(h, cx).await
}
async fn source_fixture(rt: &Arc<TwilightRuntime>, root: &Path) -> anyhow::Result<()> {
    let dir = root.join("source-plugin");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("plugin.json"),json!({"id":"com.example.compact-credit","name":"Compact bar fixture","version":"1.0.0","description":"Offline artist contract test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string())?;
    fs::write(
        dir.join("index.js"),
        r#"module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({id:'compact-room',name:'Compact Room',capabilities:['search','playbackUrl'],async getPlaybackUrl(){return {url:__FIXTURE_WAV__}},async searchArtists(q){return q==='Remote Guest'?[{id:'artist-17',name:'Remote Guest'}]:[]},async searchSongs(){return []},async fetchArtistTopSongs(id){if(id!=='artist-17')throw Error('wrong artist ID');return [{id:'guest-work',title:'Guest Studio Session',artist:'Remote Guest',album:'Studio',duration:75}]}})}}"#.replace("__FIXTURE_WAV__",&serde_json::to_string(&root.join("music/a1.wav"))?),
    )?;
    rt.initialize_async().await?;
    let consent = rt.preview_dev_dir_install(&dir).await?;
    anyhow::ensure!(
        consent.plugin_id == "com.example.compact-credit"
            && consent.permissions == ["network"]
            && !consent.built_in_blocked
    );
    fs::write(
        root.join("fixture-approval.json"),
        serde_json::to_vec_pretty(&consent)?,
    )?;
    rt.install_dev_directory_confirmed(&dir, true).await?;
    Ok(())
}
pub fn run(out: PathBuf, reference: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&out)?
        .keep();
    let reference: Value = serde_json::from_reader(fs::File::open(reference)?)?;
    let layout = reference["layout"].clone();
    anyhow::ensure!(layout["compact"]["left"].as_array().is_some());
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::builtins_probe::init(&profile, ThemeMode::Dark, false, &io)?;
    let preset = twilight_theme::ThemeSelection::Builtin {
        id: twilight_theme::BuiltInThemePresetId::AuroraReference,
    };
    let conf = json!({"mode":"compact","visibility":"visible","layout":layout,"playingPageMode":"inherit","playingPageVisibility":"inherit","compactVisualizerEnabled":true});
    rt.app().update_settings(|s| {
        s.active_theme = preset.clone();
        s.player_bar = Some(conf.clone());
    })?;
    rt.app()
        .playback()
        .set_play_mode(PlaybackOrderMode::Sequential)?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(HiddenLyricsCompanion);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
      cx.spawn(async move|cx|{let job=async{
        let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.apply_theme_selection(preset,None,ThemeMode::Dark,false,cx);v}))})?;
        frame(h,cx).await?;let a=capture(h,&out,"available",cx)?;anyhow::ensure!(a["favorite"]["available"]==true&&a["bar"]["track_id"]=="a1"&&a["backend"]=="bridge-pcm","fixture mismatch");
        tap(h,"pb-fav",cx).await?;let liked=capture(h,&out,"liked",cx)?;anyhow::ensure!(liked["favorite"]["liked"]==true);
        tap(h,"pb-play-pause",cx).await?;let playing=capture(h,&out,"playing",cx)?;anyhow::ensure!(playing["bar"]["is_playing"]==true,"real Bridge did not play");
        tap(h,"pb-play-pause",cx).await?;tap(h,"pb-mode",cx).await?;let ctr=capture(h,&out,"controls",cx)?;anyhow::ensure!(ctr["bar"]["is_playing"]==false&&ctr["bar"]["play_mode"]!=a["bar"]["play_mode"]);
        tap(h,"pb-next",cx).await?;let next=capture(h,&out,"next",cx)?;anyhow::ensure!(next["bar"]["track_id"]=="a2");
        tap(h,"pb-prev",cx).await?;let prev=capture(h,&out,"previous",cx)?;anyhow::ensure!(prev["bar"]["track_id"]=="a1");if prev["bar"]["is_playing"]==true{tap(h,"pb-play-pause",cx).await?;}
        tap(h,"pb-dlyrics",cx).await?;let lyr=capture(h,&out,"lyrics-on",cx)?;
        anyhow::ensure!(lyr["desktopLyrics"]["enabled"]==true&&lyr["bar"]["desktop_lyrics_on"]==true);
        let child=h.update(cx,|v,_,_|v.desktop_lyrics_win)?.ok_or_else(||anyhow::anyhow!("lyrics HWND not opened"))?;child.update(cx,|_,w,_|hidden(w))??;
        tap(h,"pb-dlyrics",cx).await?;let off=capture(h,&out,"lyrics-off",cx)?;anyhow::ensure!(off["desktopLyrics"]["enabled"]==false&&off["bar"]["desktop_lyrics_on"]==false&&h.update(cx,|v,_,_|v.desktop_lyrics_win.is_none())?);
        tap(h,"pb-title",cx).await?;anyhow::ensure!(!h.update(cx,|v,_,_|v.shared.lock().unwrap().playing_page_open)?);
        tap(h,"pb-artist-0",cx).await?;let artist=capture(h,&out,"local-artist",cx)?;anyhow::ensure!(artist["page"]=="artists"&&artist["artistSection"]=="ArtistDetail");
        tap(h,"pb-cover",cx).await?;let cover=capture(h,&out,"cover-destination",cx)?;anyhow::ensure!(cover["playingPage"]==true);
        tap(h,"pb-cover",cx).await?;anyhow::ensure!(!h.update(cx,|v,_,_|v.shared.lock().unwrap().playing_page_open)?);h.update(cx,|v,_,cx|v.navigate_to_page("home",cx))?;
        let mut custom=conf;custom["layout"]["compact"]["left"].as_array_mut().unwrap().retain(|k|k!="cover");rt.app().update_settings(|s|s.player_bar=Some(custom.clone()))?;h.update(cx,|v,_,cx|v.sync_shell_chrome(cx))?;frame(h,cx).await?;
        let none=capture(h,&out,"no-cover",cx)?;anyhow::ensure!(none["bounds"]["pb-cover"].is_null());tap(h,"pb-title",cx).await?;let title=capture(h,&out,"title-destination",cx)?;anyhow::ensure!(title["playingPage"]==true);
        tap(h,"pb-title",cx).await?;anyhow::ensure!(!h.update(cx,|v,_,_|v.shared.lock().unwrap().playing_page_open)?);
        let (svc,dir)=(rt.clone(),profile.clone());cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{source_fixture(&svc,&dir).await})).await??;
        let old=a["occurrence"].as_str().unwrap().to_owned();
        let service=rt.clone();let resolved=cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{
            service.resolve_provider_playback_url("com.example.compact-credit","compact-room",&json!({"id":"a1","title":"01 · Daybreak","source":"compact-room"}),None).await
        })).await??;
        let url=resolved["url"].as_str().ok_or_else(||anyhow::anyhow!("fixture did not resolve an audio URI: {resolved}"))?;
        anyhow::ensure!(std::path::Path::new(url).canonicalize()?==profile.join("music/a1.wav").canonicalize()?,"unexpected fixture playback URL");
        let q=twilight_core::twilight_db::queue::QueueInsertItem{track_id:"compact-room:a1".into(),snapshot_json:Some(json!({"streamUrl":url,"duration":183,"id":"compact-room:a1","source":"compact-room","providerId":"compact-room","sourceTrackId":"a1","title":"01 · Daybreak","artist":"Remote Guest","artists":[{"id":"artist-17","name":"Remote Guest"}]}).to_string())};
        rt.app().playback().load_tracks(&[q],0,PlaybackOrderMode::Sequential,"compact contract",false)?;frame(h,cx).await?;let un=capture(h,&out,"unavailable",cx)?;anyhow::ensure!(un["favorite"]["available"]==false&&un["bounds"]["pb-fav"].is_null());anyhow::ensure!(rt.toggle_playing_favorite(old).await.is_err(),"stale occurrence accepted");
        tap(h,"pb-artist-0",cx).await?;
        for _ in 0..26{frame(h,cx).await?;if h.update(cx,|v,_,_|v.search_detail.is_some())?{break}}
        let remote=capture(h,&out,"provider-artist",cx)?;
        anyhow::ensure!(remote["detail"]["providerId"]=="compact-room"&&remote["detail"]["id"]=="artist-17"&&remote["detailTracks"][0]=="Guest Studio Session","provider credit used wrong destination: {}",remote["detail"]);
        h.update(cx,|_,w,_|w.remove_window())?;fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"backend":"bridge-pcm","profile":profile,"physicalAudio":false,"favoriteOccurrence":a["occurrence"]}))?)?;Ok::<_,anyhow::Error>(())}.await;*ret.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());}).detach();
    });
    done.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("compact probe interrupted"))?
}
