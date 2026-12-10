//! Production companion/settings views with hidden HWNDs and process-local input only.
use gpui::{App, AppContext, Render, WindowHandle, prelude::*};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use twilight_windows::{common::LogicalRect, desktop_lyrics::*, tray_player::*};

#[derive(Deserialize)]
struct Inputs {
    previews: Vec<Preview>,
    taskbar: Vec<Lyrics>,
}
#[derive(Deserialize)]
struct Preview {
    name: String,
    settings: Value,
}
#[derive(Deserialize)]
struct Lyrics {
    name: String,
    settings: DesktopLyricsSettingsV3,
    session: DesktopLyricsSession,
    clock: DesktopLyricsClockSnapshot,
}
struct SettingsHost(twilight_ui::workspaces::SettingsPageModel);
impl Render for SettingsHost {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        gpui::div().size_full().bg(gpui::rgb(0x121212)).child(
            twilight_ui::workspaces::SettingsPageView::new("desktop-preview-host", self.0.clone())
                .available_width(1264.),
        )
    }
}
async fn settle<T: 'static>(h: WindowHandle<T>, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            w.refresh();
            let _ = w.draw(cx);
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    Ok(())
}
async fn key<T: 'static>(
    h: WindowHandle<T>,
    key: &'static str,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let hwnd = twilight_app::capture::extract_window_hwnd(w).unwrap();
        anyhow::ensure!(
            !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != hwnd,
            "input window must remain hidden and inactive"
        );
        let keystroke = gpui::Keystroke::parse(key)?;
        w.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    settle(h, cx).await
}
fn capture<T: 'static>(
    h: WindowHandle<T>,
    path: &Path,
    crop: bool,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, w, cx| {
        let hwnd = twilight_app::capture::extract_window_hwnd(w).unwrap();
        anyhow::ensure!(
            !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool(),
            "capture window became visible"
        );
        anyhow::ensure!(
            unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } != hwnd,
            "capture window became foreground"
        );
        let mut image = w.render_to_image()?;
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("gpui-tray-"))
        {
            anyhow::ensure!(
                w.viewport_size() == gpui::size(gpui::px(360.), gpui::px(176.))
                    && image.width() == 360
                    && image.height() == 176,
                "tray capture must have a 360×176 layout and frame: {:?} / {}×{}",
                w.viewport_size(),
                image.width(),
                image.height()
            );
        }
        for pixel in image.pixels_mut() {
            let a = u32::from(pixel[3]);
            if a > 0 && a < 255 {
                for c in &mut pixel.0[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        image.save(path)?;
        let audit = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let surface = audit
            .get("desktop-preview-lines")
            .and_then(|v| v.first())
            .copied();
        if crop {
            let b = surface.ok_or_else(|| anyhow::anyhow!("preview surface missing"))?;
            let scale = w.scale_factor();
            let (x, y, width, height) = (
                (b[0] * scale).round().max(0.) as u32,
                (b[1] * scale).round().max(0.) as u32,
                (b[2] * scale).round() as u32,
                (b[3] * scale).round() as u32,
            );
            anyhow::ensure!(
                x + width <= image.width() && y + height <= image.height(),
                "preview was not scrolled fully into view: {b:?}"
            );
            image::imageops::crop_imm(&image, x, y, width, height)
                .to_image()
                .save(
                    path.with_file_name(
                        path.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .replace("-full", ""),
                    ),
                )?;
        }
        Ok(json!({"hidden":true,"width":image.width(),"height":image.height(),"surface":surface}))
    })?
}
fn focused(cx: &mut gpui::AsyncApp) -> String {
    cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .keys()
            .find_map(|s| s.strip_prefix("tray-focused-").map(str::to_owned))
            .unwrap_or_default()
    })
}
fn main() -> anyhow::Result<()> {
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let mut args = std::env::args_os().skip(1);
    let input: Inputs = serde_json::from_slice(&std::fs::read(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected inputs"))?,
    )?)?;
    let output = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected output"))?,
    );
    std::fs::create_dir_all(&output)?;
    let completed = Arc::new(Mutex::new(None));
    let returned = completed.clone();
    gpui_platform::application().run(move|cx:&mut App|{
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx|{
            let run=async{
                let mut retained=Vec::new();
                let mut previews=Vec::new();
                for scene in input.previews {
                    let name=scene.name;
                    let h=cx.update(|cx|{
                        let mut options=twilight_app::app_controller::main_window_options(cx);options.show=false;options.focus=false;
                        options.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(gpui::px(0.),gpui::px(0.)),gpui::size(gpui::px(1264.),gpui::px(727.)))));
                        cx.open_window_sync(options,|_,cx|cx.new(|_|SettingsHost(twilight_ui::workspaces::SettingsPageModel{
                            active_section:twilight_ui::workspaces::SettingsSectionKey::Lyrics,
                            active_anchor:Some("desktop-preview".into()),anchor_revision:1,desktop_lyrics:scene.settings,
                            desktop_lyrics_enabled:true,..Default::default()
                        })))
                    })?;
                    settle(h,cx).await?;
                    let mut record=capture(h,&output.join(format!("gpui-preview-{name}-full.png")),true,cx)?;
                    record["name"]=name.into();previews.push(record);
                    retained.push(h.into());
                }
                let mut taskbar=Vec::new();
                for scene in input.taskbar {
                    let name=scene.name;
                    let h=cx.update(|cx|{
                        let display=LogicalRect::new(0,0,1920,1080);let work=LogicalRect::new(0,0,1920,1032);
                        let mut options=DesktopLyricsWindow::window_options(&scene.settings,display,work);options.show=false;options.focus=false;
                        cx.open_window_sync(options,|_,cx|cx.new(|_|{let mut view=DesktopLyricsWindow::new(scene.settings,display,work,DesktopLyricsCallbacks::default());view.set_session(scene.session);view.push_clock(scene.clock);view}))
                    })?;
                    settle(h,cx).await?;
                    let mut record=capture(h,&output.join(format!("gpui-{}.png",name)),false,cx)?;
                    record["name"]=name.into();taskbar.push(record);
                    retained.push(h.into());
                }
                let commands=Arc::new(Mutex::new(Vec::<Value>::new()));
                let mut tray_records=Vec::new();
                for name in ["ready","loading","empty"] {
                    commands.lock().unwrap().clear();
                    let cb=commands.clone();let nav=commands.clone();let hide=commands.clone();
                    let h=cx.update(|cx|{
                        let display=cx.primary_display().ok_or_else(||anyhow::anyhow!("display unavailable"))?;
                        let b=display.visible_bounds();
                        let work=LogicalRect::new(b.origin.x.as_f32().round() as i32,b.origin.y.as_f32().round() as i32,b.size.width.as_f32().round() as i32,b.size.height.as_f32().round() as i32);
                        let mut options=TrayPlayerWindow::window_options(None,work);options.display_id=Some(display.id());options.show=false;options.focus=false;
                        cx.open_window_sync(options,|_,cx|cx.new(|_|{
                            let mut view=TrayPlayerWindow::new(TrayPlayerCallbacks{
                                on_command:Some(Arc::new(move|c|cb.lock().unwrap().push(serde_json::to_value(c).unwrap()))),
                                on_navigate:Some(Arc::new(move|target|nav.lock().unwrap().push(json!({"navigate":target})))),
                                on_hide:Some(Arc::new(move||hide.lock().unwrap().push(json!({"hide":true})))),..Default::default()
                            });
                            let state=serde_json::from_value(json!({"track":if name=="empty"{Value::Null}else{json!({"id":"tray-fixture","title":"Night Bloom","artist":"Echo Quartet"})},"duration":if name=="empty"{0.}else{120.},"currentTime":12.,"volume":0.7,"queueLength":2,"queueIndex":0,"isLoading":name=="loading"})).unwrap();
                            view.set_state(state,0);view
                        }))
                    })?;
                    // Hidden Win32 windows defer their initial placement until shown.
                    // Apply only the fixture client size, without visibility or activation.
                    cx.update_window(h.into(),|_,w,cx|{
                        use windows::Win32::{Foundation::RECT,UI::WindowsAndMessaging::{GetClientRect,GetWindowRect,SetWindowPos,SWP_NOACTIVATE,SWP_NOZORDER,SWP_NOMOVE}};
                        let hwnd=twilight_app::capture::extract_window_hwnd(w).unwrap();
                        let scale=w.scale_factor();
                        let mut outer=RECT::default();let mut client=RECT::default();
                        unsafe{GetWindowRect(hwnd,&mut outer)?;GetClientRect(hwnd,&mut client)?;}
                        let width=(360.*scale).round() as i32+(outer.right-outer.left)-(client.right-client.left);
                        let height=(176.*scale).round() as i32+(outer.bottom-outer.top)-(client.bottom-client.top);
                        unsafe{SetWindowPos(hwnd,None,0,0,width,height,SWP_NOACTIVATE|SWP_NOZORDER|SWP_NOMOVE)}?;
                        // WM_SIZE runs synchronously while this update owns Window. Read
                        // the platform's measured content size after that callback.
                        w.bounds_changed(cx);
                        Ok::<_,anyhow::Error>(())
                    })??;
                    settle(h,cx).await?;
                    let mut keys=Vec::new();
                    if name=="ready" {
                        for k in ["tab","tab","right","space","tab","enter","tab","enter","tab","enter","tab","space","tab","enter","escape"] {
                            key(h,k,cx).await?;keys.push(json!({"key":k,"focused":focused(cx)}));
                            if keys.len()==4 {anyhow::ensure!(*commands.lock().unwrap()==vec![json!({"type":"seek","value":12.1})],"slider Space toggled play or Right was not 0.1 sec: {:?}",commands);}
                        }
                        let expected=vec![json!({"type":"seek","value":12.1}),json!({"navigate":"local"}),json!({"navigate":"streaming"}),json!({"type":"previous"}),json!({"type":"toggle-play"}),json!({"type":"next"}),json!({"hide":true})];
                        anyhow::ensure!(*commands.lock().unwrap()==expected,"tray keys emitted wrong commands: {:?}",commands);
                    } else {
                        let expected=if name=="empty"{vec!["tray-close","tray-nav-local","tray-nav-streaming","tray-prev","tray-next","tray-close"]}else{vec!["tray-close","tray-scrub","tray-nav-local","tray-nav-streaming","tray-prev","tray-next","tray-close"]};
                        for id in expected {key(h,"tab",cx).await?;let actual=focused(cx);anyhow::ensure!(actual==id,"{name} Tab expected {id}, found {actual}");keys.push(json!({"key":"tab","focused":actual}));}
                    }
                    let mut record=capture(h,&output.join(format!("gpui-tray-{name}.png")),false,cx)?;
                    record["name"]=name.into();record["keys"]=json!(keys);record["commands"]=json!(*commands.lock().unwrap());tray_records.push(record);
                    retained.push(h.into());
                }
                for h in retained { cx.update_window(h,|_,w,_|w.remove_window())?; }
                std::fs::write(output.join("native.json"),serde_json::to_vec_pretty(&json!({"previews":previews,"taskbar":taskbar,"tray":tray_records}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *completed.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());
        }).detach();
    });
    returned
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
