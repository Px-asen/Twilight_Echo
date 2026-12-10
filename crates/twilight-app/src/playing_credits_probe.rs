//! Actual player cover column under the source's artwork and custom-background color policies.
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::json;
use twilight_core::{NowPlayingBackground as Backdrop, twilight_db as db};
use twilight_theme::{AppBackgroundPage, AppBackgroundSettings};

type H = WindowHandle<TwilightDesktopApp>;

async fn capture(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &std::path::Path,
    name: &str,
    tone: ThemeMode,
    material: Backdrop,
    custom: Option<&str>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut bg = AppBackgroundSettings::default();
    if let Some(hex) = custom {
        let page = bg.pages.get_mut(&AppBackgroundPage::Player).unwrap();
        page.inherit = false;
        page.base.customized = Some(true);
        page.base.light = hex.into();
        page.base.dark = hex.into();
    }
    rt.app().update_settings(|s| {
        s.theme = tone;
        s.now_playing_background = material;
        s.app_background = bg.clone();
    })?;
    h.update(cx, |v, _, cx| {
        v.apply_theme_selection(Default::default(), None, tone, false, cx);
        ActiveThemeState::update_global(cx, |t| {
            t.now_playing_background = match material {
                Backdrop::Fluid => "fluid",
                Backdrop::Blur => "blur",
                Backdrop::Solid => "solid",
            }
            .into();
            t.app_background = bg;
        });
        v.set_playing_page_open(true, cx);
        v.sync_shell_chrome(cx);
    })?;
    for _ in 0..24 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            let p = v.playing_music.read(cx);
            p.stage.backdrop == material
                && p.model.theme_mode == tone
                && p.stage.page_background_ink.is_some() == custom.is_some()
                && (custom.is_some()
                    || material == Backdrop::Fluid
                    || p.stage.is_static_material_ready())
        })? {
            break;
        }
    }
    h.update(cx,|v,w,cx|{
        hidden(w)?;let p=v.playing_music.read(cx);anyhow::ensure!(p.model.track_title=="黎明前"&&p.stage.backdrop==material&&p.model.theme_mode==tone&&p.stage.page_background_ink.is_some()==custom.is_some());
        if custom.is_none()&&material!=Backdrop::Fluid{anyhow::ensure!(p.stage.is_static_material_ready(),"static material did not settle");}
        let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let title=audit.get("playing-track-title").and_then(|s|s.first()).ok_or_else(||anyhow::anyhow!("missing painted title"))?;
        let artist=audit.get("playing-artist-0").and_then(|s|s.first()).ok_or_else(||anyhow::anyhow!("missing painted artist"))?;
        let t=cx.global::<ActiveThemeState>();
        let bytes=|c:gpui::Hsla|{let c:gpui::Rgba=c.into();[c.r,c.g,c.b,c.a].map(|x|(255.*x).round() as u8)};
        let (tc,ac)=p.stage.page_background_ink.unwrap_or_else(||(t.tokens.color("playback.track.title"),t.tokens.color("playback.track.artist")));
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"title":title,"artist":artist,"titleInk":bytes(tc),"artistInk":bytes(ac),"tone":tone,"backdrop":material,"custom":custom,"cover":p.model.cover_url,"hidden":true}))?)?;
        Ok::<_,anyhow::Error>(())
    })?
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let temp = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", temp.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::live_route_probe::init(temp.path(), &io)?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
    cx.spawn(async move|cx|{let job=async{
        let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
        capture(h,&rt,&out,"light-fluid",ThemeMode::Light,Backdrop::Fluid,None,cx).await?;
        capture(h,&rt,&out,"dark-fluid",ThemeMode::Dark,Backdrop::Fluid,None,cx).await?;
        let paths=rt.app().paths();fs::create_dir_all(&paths.cover_cache_dir)?;fs::write(paths.cover_cache_dir.join("journal-credits.png"),include_bytes!("../../../resources/icon.png"))?;
        rt.app().db().write(|tx|{tx.execute("UPDATE tracks SET cover_ref='journal-credits.png' WHERE id='catalog-local-1'",[])?;Ok(())})?;
        let state=rt.app().playback().load_tracks(&[db::queue::QueueInsertItem{track_id:"catalog-local-1".into(),snapshot_json:None}],0,twilight_core::PlaybackOrderMode::ListLoop,"library",false)?;
        h.update(cx,|v,_,cx|v.project_playback(&rt,&state,cx))?;
        capture(h,&rt,&out,"light-cover-blur",ThemeMode::Light,Backdrop::Blur,None,cx).await?;
        capture(h,&rt,&out,"dark-cover-blur",ThemeMode::Dark,Backdrop::Blur,None,cx).await?;
        capture(h,&rt,&out,"solid-art",ThemeMode::Light,Backdrop::Solid,None,cx).await?;
        capture(h,&rt,&out,"custom-paper",ThemeMode::Light,Backdrop::Solid,Some("#f4f1e8"),cx).await?;
        capture(h,&rt,&out,"custom-night",ThemeMode::Dark,Backdrop::Solid,Some("#171e2b"),cx).await?;
        Ok::<_,anyhow::Error>(())
    }.await;*done.lock().unwrap()=Some(job);cx.update(|c|c.quit());}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no probe result"))?
}
