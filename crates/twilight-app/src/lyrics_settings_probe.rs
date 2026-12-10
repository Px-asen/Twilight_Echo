//! Feature-gated invisible integration fixture: real settings controller, editor and store.
use super::*;
use gpui::{AsyncApp, WindowHandle};

pub(super) fn hidden(window: &Window) -> anyhow::Result<()> {
    let hwnd =
        crate::capture::extract_window_hwnd(window).ok_or_else(|| anyhow::anyhow!("HWND"))?;
    anyhow::ensure!(
        !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool(),
        "probe became visible"
    );
    anyhow::ensure!(
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } != hwnd,
        "probe became foreground"
    );
    Ok(())
}
pub(super) async fn frame(h: WindowHandle<TwilightDesktopApp>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    Ok(())
}
pub(super) fn click(h: WindowHandle<TwilightDesktopApp>, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(
            p.y > px(40.) && p.y < w.viewport_size().height,
            "{id} is outside viewport: {b:?}"
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) fn key(
    h: WindowHandle<TwilightDesktopApp>,
    key: &'static str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let stroke = gpui::Keystroke::parse(key)?;
        w.dispatch_keystroke(stroke.clone(), cx);
        w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    name: &str,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        let s=v.shared.lock().unwrap();
        let evidence=serde_json::json!({"hidden":true,"settings":v.runtime.as_ref().unwrap().app().settings().snapshot(),"preview":v.playing_music.read(cx).model.appearance,"pending":v.settings_domain.lyrics.dirty(),"error":v.settings_domain.lyrics.error,"editorOpen":v.lyric_editor.is_some(),"section":s.settings_workspace.active_section,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements});
        fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&evidence)?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) async fn anchor(
    h: WindowHandle<TwilightDesktopApp>,
    id: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx, |v, _, cx| {
        let mut s = v.shared.lock().unwrap();
        s.settings_workspace.active_anchor = Some(id.into());
        s.settings_workspace.anchor_revision += 1;
        cx.notify();
    })?;
    frame(h, cx).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    // Set once, before any runtime threads: all writes are contained in this fixture.
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx|{
        gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx|{
            let run=async{
                let rt=TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(out.join("profile"),None))?;
                rt.app().update_settings(|s|{s.onboarding_completed=true;s.online_lyrics_fallback=false;s.watch_library=false;s.smtc_enabled=false;s.lyrics_appearance=Some(serde_json::to_value(twilight_pages::playing_music::LyricsAppearanceSettings::default()).unwrap());})?;
                let h=cx.update(|cx|{
                    let mut options=main_window_options(cx);options.show=false;options.focus=false;
                    options.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));
                    cx.open_window_sync(options,|w,cx|cx.new(|cx|{
                        let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.refresh_settings_projection();
                        v.set_active_tool(Some(TitleBarTool::Settings),cx);
                        v.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::Lyrics;
                        v
                    }))
                })?;
                frame(h,cx).await?;snap(h,"quick",&out,cx)?;
                click(h,"lyrics-align-right",cx)?;frame(h,cx).await?;
                click(h,"lyrics-karaoke",cx)?;frame(h,cx).await?;
                click(h,"lyrics-online-fallback",cx)?;frame(h,cx).await?;
                click(h,"lyrics-value-fontSize",cx)?;frame(h,cx).await?;
                key(h,"ctrl-a",cx)?;key(h,"3",cx)?;key(h,"1",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                let saved=rt.app().settings().snapshot();let a=saved.lyrics_appearance.as_ref().unwrap();
                anyhow::ensure!(a["align"]=="right"&&a["karaokeEnabled"]==false&&a["styles"]["translation"]["fontSize"]==31.&&saved.online_lyrics_fallback,"actual quick controls did not persist: {a}");
                snap(h,"edited",&out,cx)?;
                // Invalid values cancel; decimal values preserve precision and snap to the step.
                click(h,"lyrics-value-fontSize",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"x",cx)?;key(h,"enter",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["fontSize"]==31.,"invalid text changed size");
                click(h,"lyrics-details",cx)?;frame(h,cx).await?;
                anchor(h,"lyrics-weight",cx).await?;snap(h,"details",&out,cx)?;
                click(h,"lyrics-value-lineHeight",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;
                for k in ["2",".","3","3","enter"]{key(h,k,cx)?;}frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["lineHeight"]==2.35,"decimal input did not normalize");
                click(h,"lyrics-focusLineCount-3",cx)?;frame(h,cx).await?;
                click(h,"lyrics-colorMode-custom",cx)?;frame(h,cx).await?;
                anchor(h,"lyrics-customizer",cx).await?;snap(h,"custom",&out,cx)?;
                click(h,"lyrics-open-editor",cx)?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,_|v.lyric_editor.is_some())?,"advanced editor did not open");snap(h,"editor",&out,cx)?;
                h.update(cx,|v,_,cx|v.close_lyric_editor(cx))?;frame(h,cx).await?;
                anchor(h,"lyrics-font",cx).await?;
                click(h,"lyrics-font-family-trigger",cx)?;frame(h,cx).await?;
                click(h,"lyrics-font-family-opt-4",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["styles"]["romanization"]["fontFamily"]=="sarasa","font menu did not save");
                // Exercise the real slider path while the store refuses writes.
                let blocker=rt.app().paths().settings_path.with_extension("json.tmp");fs::create_dir(&blocker)?;
                click(h,"lyrics-slider-fontSize",cx)?;frame(h,cx).await?;
                let preview=h.update(cx,|v,_,cx|{
                    anyhow::ensure!(v.settings_domain.lyrics.dirty()&&!v.settings_domain.lyrics.error.is_empty(),"failed slider draft lost");
                    let live=v.playing_music.read(cx).model.appearance.font_size;
                    anyhow::ensure!(live!=31.,"slider preview did not move");
                    v.sync_shell_chrome(cx);
                    anyhow::ensure!(v.playing_music.read(cx).model.appearance.font_size==live,"periodic projection overwrote preview");
                    Ok::<_,anyhow::Error>(live)
                })??;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["fontSize"]==31.,"failed save changed confirmed state");
                anchor(h,"lyrics-customizer",cx).await?;snap(h,"save-failed",&out,cx)?;
                click(h,"lyrics-open-editor",cx)?;frame(h,cx).await?;
                anyhow::ensure!(!h.update(cx,|v,_,_|v.lyric_editor.is_some())?,"editor opened with unsaved conflicting draft");
                fs::remove_dir(blocker)?;
                click(h,"lyrics-retry-save",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["fontSize"]==preview,"retry did not save preview");
                anchor(h,"lyrics-line-gap",cx).await?;
                click(h,"lyrics-value-lineHeight",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;key(h,"1",cx)?;key(h,"escape",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["lineHeight"]==2.35,"Escape saved a cancelled value");
                click(h,"lyrics-value-lineHeight",cx)?;frame(h,cx).await?;key(h,"ctrl-a",cx)?;
                for k in ["2",".","1"] {key(h,k,cx)?;}
                click(h,"lyrics-focusLineCount-5",cx)?;frame(h,cx).await?;
                anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance.unwrap()["lineHeight"]==2.1,"blur did not commit typed value");
                h.update(cx,|v,_,cx|v.flush_lyrics_settings(cx))??;
                h.update(cx,|_,w,_|w.remove_window())?;
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&serde_json::json!({"passed":true,"hidden":true,"settings":rt.app().settings().snapshot()}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *finished.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());
        }).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe incomplete"))?
}
