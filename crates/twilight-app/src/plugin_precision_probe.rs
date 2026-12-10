use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::path::Path;
use twilight_ui::workspaces::settings_workspace::{
    PluginSettingsFormModel, PluginSettingsFormView,
};
const ISLAND: &str = "com.bad0rang3.dynamic-island";
const QA: &str = "org.twilightecho.qa.precision";
const COLOR: &str = "appearance.backgroundColor";
const RANGE: &str = "layout.collapsedWidth";
type Main = WindowHandle<TwilightDesktopApp>;
type Win = WindowHandle<Sheet>;
struct Sheet {
    app: Entity<TwilightDesktopApp>,
    pid: String,
    scroll: ScrollHandle,
    _sub: Subscription,
}
impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = self.app.read(cx);
        let s = a.shared.lock().unwrap();
        let f = s
            .settings_workspace
            .plugin_forms
            .iter()
            .find(|f| f.plugin_id == self.pid)
            .cloned();
        div()
            .id("precision-sheet")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(rgb(0x17181a))
            .child(
                div()
                    .w_full()
                    .p(px(24.))
                    .text_size(px(14.))
                    .line_height(relative(1.65))
                    .text_color(rgb(0xf7f7f2))
                    .child(
                        div()
                            .mb(px(14.))
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child(if self.pid == ISLAND {
                                "灵动岛 DIY"
                            } else {
                                "精确字段"
                            }),
                    )
                    .when_some(f, |d, f| {
                        d.child(
                            PluginSettingsFormView::new("precision", f)
                                .actions(super::settings_controller::plugin_form_actions(
                                    &a.event_queue,
                                ))
                                .w_full(),
                        )
                    }),
            )
    }
}
fn safe_desktop() -> anyhow::Result<()> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetThreadDesktop(t: u32) -> isize;
        fn GetUserObjectInformationW(
            h: isize,
            index: i32,
            info: *mut std::ffi::c_void,
            n: u32,
            needed: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    let mut buf = [0u16; 192];
    let mut used = 0;
    let ok = unsafe {
        GetUserObjectInformationW(
            GetThreadDesktop(GetCurrentThreadId()),
            2,
            buf.as_mut_ptr().cast(),
            384,
            &mut used,
        )
    };
    let name =
        String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())]);
    anyhow::ensure!(
        ok != 0
            && name.starts_with("TwilightEcho-Precision-")
            && Some(name) == std::env::var("TWILIGHT_GPUI_PRIVATE_DESKTOP").ok(),
        "private test desktop required; no color dialog opened"
    );
    Ok(())
}
fn click_at(w: Win, p: Point<Pixels>, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(w.into(), |_, w, c| {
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
    Ok(())
}
fn key(v: Win, key: &'static str, text: Option<&str>, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(v.into(), |_, w, c| {
        let mut k = Keystroke::parse(key).map_err(|e| anyhow::anyhow!("{e}"))?;
        k.key_char = text.map(Into::into);
        w.dispatch_keystroke(k.clone(), c);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), c);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn hit(v: Win, id: &str, c: &mut AsyncApp) -> anyhow::Result<Point<Pixels>> {
    for _ in 0..40 {
        let b = c.update_window(v.into(), |_, w, c| {
            c.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .remove(id);
            w.refresh();
            w.draw(c).clear(c);
            c.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .copied()
        })?;
        if let Some(b) = b {
            let y = b[1] + b[3] * 0.5;
            if (15.0..695.0).contains(&y) {
                return Ok(point(px(b[0] + b[2] * 0.5), px(y)));
            }
            c.update_window(v.into(), |_, w, c| {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(500.), px(520.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            px(if y > 695. { -220. } else { 220. }),
                        )),
                        ..Default::default()
                    }),
                    c,
                );
            })?;
        }
        c.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    anyhow::bail!("no visible {id}")
}
async fn press(v: Win, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    let p = hit(v, id, c).await?;
    click_at(v, p, c)
}
async fn snap(v: Win, out: &Path, name: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    c.update_window(v.into(), |_, w, c| {
        w.refresh();
        w.draw(c).clear(c);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn read(h: Main, pid: &str, c: &mut AsyncApp) -> anyhow::Result<Option<PluginSettingsFormModel>> {
    Ok(h.update(c, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .settings_workspace
            .plugin_forms
            .iter()
            .find(|f| f.plugin_id == pid && !f.fields.is_empty())
            .cloned()
    })?)
}
async fn wait(
    h: Main,
    pid: &str,
    c: &mut AsyncApp,
    desc: &str,
    p: impl Fn(&PluginSettingsFormModel) -> bool,
) -> anyhow::Result<PluginSettingsFormModel> {
    let t = Instant::now();
    loop {
        if let Some(f) = read(h, pid, c)?
            && p(&f)
        {
            return Ok(f);
        }
        anyhow::ensure!(
            t.elapsed() < Duration::from_secs(10),
            "{desc}: {:?}",
            read(h, pid, c)?.map(|f| (f.busy, f.feedback.clone(), val(&f, COLOR), val(&f, RANGE)))
        );
        c.background_executor()
            .timer(Duration::from_millis(45))
            .await;
    }
}
fn val(f: &PluginSettingsFormModel, key: &str) -> String {
    f.fields
        .iter()
        .find(|s| s.key == key)
        .map(|s| s.value.clone())
        .unwrap_or_default()
}
fn chooser(owner: isize, out: PathBuf, accept: bool) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Controls::Dialogs::{COLOR_BLUE, COLOR_GREEN, COLOR_RED};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GW_OWNER, GetDlgItem, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
        PostMessageW, SendMessageW, WM_COMMAND, WM_SETTEXT,
    };
    safe_desktop()?;
    let begin = Instant::now();
    let dialog = loop {
        let mut prev = None;
        let mut found = None;
        while let Ok(h) = unsafe { FindWindowExW(None, prev, windows::core::w!("#32770"), None) } {
            if h.0.is_null() {
                break;
            }
            prev = Some(h);
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(h, Some(&mut pid));
            }
            if pid == std::process::id()
                && unsafe { GetWindow(h, GW_OWNER) }
                    .ok()
                    .is_some_and(|v| v.0 as isize == owner)
                && unsafe { IsWindowVisible(h) }.as_bool()
                && unsafe { GetDlgItem(Some(h), COLOR_RED as i32) }.is_ok()
            {
                found = Some(h);
                break;
            }
        }
        if let Some(h) = found {
            break h;
        }
        anyhow::ensure!(
            begin.elapsed() < Duration::from_secs(12),
            "owned native RGB picker never opened"
        );
        std::thread::sleep(Duration::from_millis(30));
    };
    std::thread::sleep(Duration::from_millis(150));
    if accept {
        for (id, n) in [(COLOR_RED, 17), (COLOR_GREEN, 113), (COLOR_BLUE, 183)] {
            let child = unsafe { GetDlgItem(Some(dialog), id as i32) }?;
            let txt = n.to_string().encode_utf16().chain([0]).collect::<Vec<_>>();
            unsafe {
                SendMessageW(
                    child,
                    WM_SETTEXT,
                    Some(WPARAM(0)),
                    Some(LPARAM(txt.as_ptr() as isize)),
                );
                SendMessageW(
                    dialog,
                    WM_COMMAND,
                    Some(WPARAM((0x0300 << 16) | id as usize)),
                    Some(LPARAM(child.0 as isize)),
                );
            }
        }
    }
    crate::capture::capture_hwnd_raw_to_png(
        dialog.0 as isize,
        &out.join(if accept {
            "picker-selected.png"
        } else {
            "picker-cancel.png"
        }),
    )?;
    unsafe {
        PostMessageW(
            Some(dialog),
            WM_COMMAND,
            WPARAM(if accept { 1 } else { 2 }),
            LPARAM(0),
        )
    }?;
    Ok(())
}
const FORM: &str = r#"export async function activate(ctx){const u=ctx.twilight.ui,s=ctx.settings;const fresh={'appearance.backgroundColor':'#224466','layout.collapsedWidth':'0'};const panel=async()=>{const v=await s.get('config')||fresh;return{kind:'settings-form',submitCommand:'prec.save',resetCommand:'prec.reset',fields:[{type:'color',key:'appearance.backgroundColor',label:'参考色',value:v['appearance.backgroundColor']},{type:'range',key:'layout.collapsedWidth',label:'偏移',unit:'dB',min:-2.5,max:4,step:0.25,value:v['layout.collapsedWidth']}]}};await u.register({id:'precision-diy',kind:'settingsPanel',title:'精确字段',command:'prec.open',autoLoad:true});u.onCommand('prec.open',panel);u.onCommand('prec.save',async v=>{await s.set('config',v);return {form:await panel(),message:'已保存'}});u.onCommand('prec.reset',async()=>{await s.set('config',fresh);return{form:await panel(),message:'已恢复'}})}"#;
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    safe_desktop()?;
    fs::create_dir_all(&out)?;
    let cold = std::env::var_os("TWILIGHT_GPUI_PRECISION_REOPEN").map(PathBuf::from);
    let reopen = cold.is_some();
    let profile = cold.unwrap_or(out.join("profile"));
    fs::create_dir_all(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let qa = std::env::var_os("TWILIGHT_GPUI_PRECISION_DRAFT").is_some();
    let pid = if qa { QA } else { ISLAND };
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    let bd = out.join("bundled");
    fs::create_dir_all(&bd)?;
    cfg.bundled_plugins_dir = Some(bd);
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.developer_mode = true;
        s.watch_library = false;
        s.smtc_enabled = false;
        s.online_lyrics_fallback = false;
    })?;
    // Keep the official plugin worker and its host-RPC service alive while GPUI runs.
    let plugin_runtime = tokio::runtime::Runtime::new()?;
    plugin_runtime.block_on(async{
    if !reopen{let path=if qa{let path=out.join("test-panel");fs::create_dir_all(&path)?;fs::write(path.join("plugin.json"),serde_json::to_vec(&json!({"id":QA,"name":"精确字段","description":"非实时设置的颜色和精确步长验证","version":"1.0.0","author":"Twilight QA","license":"MIT","type":["ui"],"main":"index.mjs","apiVersion":4,"permissions":["settings","ui:inject"],"engines":{"twilightEcho":">=0.1.0"}}))?)?;fs::write(path.join("index.mjs"),FORM)?;path}else{PathBuf::from(std::env::var("TWILIGHT_GPUI_PLUGIN_PRECISION")?)};
      if !qa {rt.plugin_manager().settings_repository().set(pid,"visible",json!(false),false)?;}rt.plugin_manager().install_dev_directory(&path,true).await?;
    }rt.plugin_manager().discover_plugins().await?;rt.plugin_manager().ensure_plugin_active(pid).await?;let raw=rt.invoke_plugin_command(pid,if qa{"prec.open"}else{"dynamic-island.settings.open"},&[json!({"source":"settingsPanel"})]).await?;
    fs::write(out.join("source-form.json"),serde_json::to_vec_pretty(&raw)?)?;Ok::<_,anyhow::Error>(())
 })?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    let shutdown = rt.clone();
    let plugin_executor = plugin_runtime.handle().clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
 cx.spawn(async move|cx|{let job=async{
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
 let app=h.update(cx,|a,w,cx|{crate::capture::present_motion_fixture(w,1040.,720.)?;a.set_active_tool(Some(TitleBarTool::Settings),cx);a.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::System,Some("plugin-settings".into())),w,cx);a.handle_settings_domain_event(super::settings_controller::Event::System(twilight_ui::workspaces::settings_workspace::SystemSettingsCommand::TogglePluginSettings(true)),w,cx);Ok::<_,anyhow::Error>(cx.entity())})??;
 let f=wait(h,pid,cx,"installed settings",|f|!f.busy&&!val(f,COLOR).is_empty()).await?;
 let v=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.titlebar=None;cx.open_window_sync(o,|_,cx|cx.new(|cx|{let sub=cx.observe(&app,|_,_,cx|cx.notify());Sheet{pid:pid.into(),app,scroll:ScrollHandle::new(),_sub:sub}}))})?;
 let owner=v.update(cx,|_,w,_|{crate::capture::present_motion_fixture(w,1000.,720.)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as isize)})??;
 super::navigation_motion_probe::resize(v,1000.,720.,cx).await?;
 let ownerkey=f.owner();let color=format!("settings-precision-{ownerkey}-{COLOR}-color");let num=format!("settings-precision-{ownerkey}-{RANGE}-number");let track=format!("settings-precision-{ownerkey}-{RANGE}-track");
 let action=|a:&str|format!("settings-plugin-{}-{}-{a}",pid,f.panel_id);
 let latest=if qa{"1.75"}else{"266"};
 let initial_color=if qa{"#224466"}else{"#000000"};let init_range=if qa{"0"}else{"250"};
 let stored=||rt.plugin_manager().settings_repository().get(pid,"config");
 if reopen {anyhow::ensure!(val(&f,COLOR)=="#1171b7"&&val(&f,RANGE)==latest,"cold form failed");snap(v,&out,"05-reopened",cx).await?;press(v,&action("reset"),cx).await?;let reset=wait(h,pid,cx,"restored defaults",|f|!f.busy&&val(f,COLOR)==initial_color&&val(f,RANGE)==init_range).await?;
  snap(v,&out,"06-reset",cx).await?;fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"reopened":true,"resetColor":val(&reset,COLOR),"resetRange":val(&reset,RANGE),"stored":stored()?}))?)?;return Ok::<_,anyhow::Error>(());
 }
 let before=stored()?;snap(v,&out,"00-initial",cx).await?;
 for accept in [false,true]{let folder=out.clone();let dialog=cx.background_executor().spawn(async move{chooser(owner,folder,accept)});press(v,&color,cx).await?;dialog.await?;cx.background_executor().timer(Duration::from_millis(180)).await;
  if !accept{anyhow::ensure!(stored()?==before&&val(&read(h,pid,cx)?.unwrap(),COLOR)==initial_color,"dismiss wrote a value");}else{wait(h,pid,cx,"confirmed color",|f|!f.busy&&val(f,COLOR)=="#1171b7").await?;}
 }
 snap(v,&out,"01-color",cx).await?;
 press(v,&num,cx).await?;key(v,"ctrl-a",None,cx)?;key(v,"a",Some("42"),cx)?;key(v,"escape",None,cx)?;cx.background_executor().timer(Duration::from_millis(100)).await;anyhow::ensure!(val(&read(h,pid,cx)?.unwrap(),RANGE)==init_range,"Escape changed the value");
 press(v,&num,cx).await?;key(v,"ctrl-a",None,cx)?;key(v,"a",Some(if qa{"1.38"}else{"263"}),cx)?;key(v,"enter",None,cx)?;
 wait(h,pid,cx,"step quantization",|f|!f.busy&&val(f,RANGE)==if qa{"1.5"}else{"264"}).await?;snap(v,&out,"02-typed",cx).await?;
 let p=hit(v,&track,cx).await?;click_at(v,p,cx)?;cx.background_executor().timer(Duration::from_millis(250)).await;
 key(v,"end",None,cx)?;wait(h,pid,cx,"slider End",|f|!f.busy&&val(f,RANGE)==if qa{"4"}else{"360"}).await?;
 key(v,"left",None,cx)?;wait(h,pid,cx,"keyboard step",|f|!f.busy&&val(f,RANGE)==if qa{"3.75"}else{"358"}).await?;
 press(v,&num,cx).await?;key(v,"ctrl-a",None,cx)?;key(v,"a",Some(latest),cx)?;key(v,"enter",None,cx)?;
 wait(h,pid,cx,"final value",|f|!f.busy&&val(f,RANGE)==latest).await?;snap(v,&out,"03-keyboard",cx).await?;
 if qa {anyhow::ensure!(stored()?==before,"non-live drafts persisted early");press(v,&action("submit"),cx).await?;}
 let t=Instant::now();loop{let conf=stored()?.unwrap_or(Value::Null);let correct=if qa{conf[RANGE]==latest&&conf[COLOR]=="#1171b7"}else{conf["layout"]["collapsedWidth"]==266&&conf["appearance"]["backgroundColor"].as_str().is_some_and(|s|s.eq_ignore_ascii_case("#1171b7"))};if correct{break}anyhow::ensure!(t.elapsed()<Duration::from_secs(9),"persistence mismatch {conf}");cx.background_executor().timer(Duration::from_millis(35)).await;}
 fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"owner":ownerkey,"live":f.live,"cancelRetained":true,"confirmed":"#1171b7","step":if qa{0.25}else{2.},"final":latest,"stored":stored()?}))?)?;Ok::<_,anyhow::Error>(())
 }.await;
 // Run the worker's shutdown on its owning executor, before GPUI drops
 // the host-RPC tasks. Disposing Tokio first can leave its pipe read alive.
 let closed = plugin_executor.spawn(async move {shutdown.shutdown_async().await}).await;
 let closed: anyhow::Result<()> = match closed {
     Ok(v)=>v.map_err(Into::into),Err(e)=>Err(e.into())
 };
 *result.lock().unwrap()=Some(job.and(closed));
 cx.update(|cx|cx.quit());}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no result"))?
}
