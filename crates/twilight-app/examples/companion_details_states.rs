//! Production companion/settings views with hidden HWNDs and process-local input only.
use gpui::{App, AppContext, Render, WindowHandle, prelude::*};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use twilight_windows::{common::LogicalRect, desktop_lyrics::*};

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
                for h in retained { cx.update_window(h,|_,w,_|w.remove_window())?; }
                std::fs::write(output.join("native.json"),serde_json::to_vec_pretty(&json!({"previews":previews,"taskbar":taskbar}))?)?;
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
