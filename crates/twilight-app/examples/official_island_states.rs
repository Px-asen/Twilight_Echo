//! Hidden Windows comparison for the pinned Dynamic Island plugin. Arguments: prepared packages, new report directory.
use anyhow::{Context as _, ensure};
use gpui::{
    App, AppContext as _, Context, IntoElement, MouseButton, Render, Window, WindowHandle,
    WindowOptions, div, px,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};
use twilight_shell::{
    metrics::ShellRect,
    view_model::{HifiPanelTab, PlayerExtensionButton, ShellAction, ShellActions, ShellViewModel},
};
use twilight_windows::{DynamicIslandCallbacks, DynamicIslandWindow};
const ID: &str = "com.bad0rang3.dynamic-island";
struct Deck {
    model: ShellViewModel,
    actions: ShellActions,
}
impl Render for Deck {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui::prelude::*;
        div()
            .relative()
            .w_full()
            .h_full()
            .child(twilight_shell::drawers::render_hifi_panel(
                &self.model,
                ShellRect::new(0., 0., 580., 780.),
                &self.actions,
            ))
    }
}
async fn draw<T: 'static>(
    h: WindowHandle<T>,
    cx: &mut gpui::AsyncApp,
    path: &Path,
    viewport:(u32,u32),
) -> anyhow::Result<()> {
    let raw=cx.update_window(h.into(), |_,w,_| {
        let hwnd=twilight_app::capture::extract_window_hwnd(w).context("missing HWND")?;
        unsafe {
            ensure!(!windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool(),"test target was visible before sizing");
            ensure!(windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()!=hwnd,"test target had focus before sizing");
        }
        Ok::<_,anyhow::Error>(hwnd.0 as usize)
    })??;
    for (width,height) in [(viewport.0+1,viewport.1+1),viewport] {
        cx.background_executor().spawn(async move {
            twilight_app::app_controller::settings_navigation_probe::size_hidden(raw,width as i32,height as i32)
        }).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
    }
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            let hwnd = twilight_app::capture::extract_window_hwnd(w).context("missing HWND")?;
            use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible};
            ensure!(
                !unsafe { IsWindowVisible(hwnd) }.as_bool()
                    && unsafe { GetForegroundWindow() } != hwnd,
                "window became visible"
            );
            w.simulate_next_frame(cx);
            w.refresh();
            let _ = w.draw(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(std::time::Duration::from_millis(60))
            .await;
    }
    cx.update_window(h.into(), |_, w, _| {
        let frame = w.render_to_image()?;
        ensure!(
            frame.dimensions()==viewport,
            "expected {viewport:?}; got {:?}; GPUI viewport {:?}",frame.dimensions(),w.viewport_size()
        );
        frame.save(path)?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn main() -> anyhow::Result<()> {
    let input = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("expected extracted pinned packages")?,
    )
    .canonicalize()?;
    let out = PathBuf::from(
        std::env::args_os()
            .nth(2)
            .context("expected new report directory")?,
    );
    fs::create_dir(&out)?;
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let profile = tempfile::tempdir()?;
    let exec = tokio::runtime::Runtime::new()?;
    let rt = exec.block_on(async {
        let mut cfg = TwilightRuntimeConfig::isolated(profile.path(), None);
        cfg.plugins_dir = Some(input);
        let rt = TwilightRuntime::new(cfg)?;
        rt.plugin_manager().discover_plugins().await?;
        rt.set_plugin_enabled(ID, true).await?;
        rt.plugin_manager().ensure_plugin_active(ID).await?;
        Ok::<_, anyhow::Error>(rt)
    })?;
    let contributions = exec.block_on(rt.list_plugin_ui_contributions());
    let c = contributions
        .into_iter()
        .find(|c| c.plugin_id == ID && c.id == "dynamic-island-toggle")
        .context("plugin did not register its HiFi button")?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move|cx|{let run=async {
            cx.update(|cx| { twilight_app::fonts::register_bundled_fonts(cx)?;twilight_ui::ActiveThemeState::init_global(cx);cx.set_global(twilight_ui::audit::NativeUiAudit::default());Ok::<_,anyhow::Error>(()) })?;
            let event=Arc::new(Mutex::new(None));let sink=event.clone();
            let mut model=ShellViewModel::default();model.hifi.open=true;model.hifi.active_tab=HifiPanelTab::Lyrics;
            model.player_extension_buttons=vec![PlayerExtensionButton{plugin_id:c.plugin_id,contribution_id:c.id,title:c.title,description:c.description.unwrap_or_default()}];
            let opts=WindowOptions{show:false,focus:false,window_bounds:Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(600.),px(800.))))),..Default::default()};
            let deck=cx.update(|cx|cx.open_window_sync(opts,|_,cx|cx.new(|_|Deck{model,actions:ShellActions::with_handler(move |a|*sink.lock().unwrap()=Some(a.clone()))})))?;
            draw(deck,cx,&out.join("gpui-hifi-extension.png"),(600,650)).await?;
            let b=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements["player-extension-com.bad0rang3.dynamic-island-dynamic-island-toggle"][0]);
            let mut slot=None;
            let sync=|slot:&mut Option<WindowHandle<DynamicIslandWindow>>,cx:&mut App|twilight_app::plugin_island::reconcile(slot,&rt,None,DynamicIslandCallbacks::default(),false,cx);
            cx.update(|cx|sync(&mut slot,cx))?;draw(slot.context("no island on activation")?,cx,&out.join("gpui-collapsed.png"),(430,223)).await?;
            let click=|cx:&mut App|->anyhow::Result<Value>{
                cx.update_window(deck.into(),|_,w,cx|{let p=gpui::point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:p,..Default::default()}),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),cx);})?;
                let Some(ShellAction::RunPlayerExtension{plugin_id,contribution_id})=event.lock().unwrap().take() else {anyhow::bail!("HiFi button did not dispatch: {b:?}")};
                Ok(exec.block_on(rt.execute_player_extension(&plugin_id,&contribution_id))?)
            };
            let hidden=cx.update(&click)?;cx.update(|cx|sync(&mut slot,cx))?;ensure!(slot.is_none(),"toggle left island open");
            let shown=cx.update(&click)?;cx.update(|cx|sync(&mut slot,cx))?;ensure!(slot.is_some(),"second click did not restore island");
            let changed=exec.block_on(rt.invoke_plugin_command(ID,"dynamic-island.settings.save",&[json!({"appearance.backgroundColor":"#234567","layout.collapsedWidth":"320","behavior.motion":"off"})]))?;
            cx.update(|cx|sync(&mut slot,cx))?;let h=slot.context("missing island after DIY")?;
            h.update(cx,|v,_,_| {ensure!(v.config.layout.collapsed_width==320 && v.config.appearance.background_color=="#234567","DIY did not reach native view");Ok::<_,anyhow::Error>(())})??;
            draw(h,cx,&out.join("gpui-custom.png"),(430,223)).await?;
            h.update(cx,|v,_,cx|{v.set_expanded(true,std::time::Instant::now());cx.notify();})?;
            draw(h,cx,&out.join("gpui-expanded.png"),(430,223)).await?;
            fs::write(out.join("operations.json"), serde_json::to_vec_pretty(&json!({"hidden":hidden,"shown":shown,"settings":changed,"visibleWindowUsed":false}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;*done.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());}).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .context("native probe did not finish")?
}
