use super::{plugin_route::Status, *};
use gpui::{AppContext, AsyncApp};
use serde_json::{Value, json};
use std::path::Path;
use twilight_shell::hub_pages::{PluginAction, PluginModalState};
type H = WindowHandle<TwilightDesktopApp>;
const ID: &str = "org.twilightecho.qa.command-cards";
const VOICE: &str = "com.mrwoods1692.provider.voicehub";
fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .remove(id);
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    super::drawer_motion_probe::click(h, id, cx)
}
async fn first_manual_hit(
    h: H,
    id: &str,
    runtime: &Arc<TwilightRuntime>,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let inspect = |cx: &mut AsyncApp| {
        h.update(cx,|a,w,cx|{
        let area=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).cloned().unwrap_or_default();
        let shared=a.shared.lock().unwrap();let shell=&a.shell.read(cx).model;
        json!({"registered":shell.pages.iter().any(|p|format!("nav-item-{}",p.id)==id),"active":shared.active_page_id,"mounted":shared.command_page.as_ref().map(|p|&p.0),"rects":area,"menuOpen":shell.menu_open,"tab":format!("{:?}",shared.active_tool),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]})
    })
    };
    let mut seen = vec![inspect(cx)?];
    let started = Instant::now();
    let mut last = None;
    let mut stable = 0;
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(65))
            .await;
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        let s = inspect(cx)?;
        let rects: Vec<[f32; 4]> = serde_json::from_value(s["rects"].clone())?;
        seen.push(s);
        if let Some(label) = rects
            .iter()
            .rev()
            .find(|r| r[2] > 18. && r[3] > 5. && r[0] > 8. && r[1] > 30.)
        {
            let point = gpui::point(px(label[0] + label[2] * 0.5), px(label[1] + label[3] * 0.5));
            if last == Some(point) {
                stable += 1
            } else {
                stable = 0;
                last = Some(point)
            }
            if stable >= 3 && started.elapsed() > Duration::from_millis(500) {
                super::drawer_motion_probe::input(h, point, cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(110))
                    .await;
                let after = inspect(cx)?;
                fs::write(
                    out.join("first-hit.json"),
                    serde_json::to_vec_pretty(
                        &json!({"samples":seen,"click":[point.x.as_f32(),point.y.as_f32()],"after":after,"manualCalls":runtime.plugin_manager().settings_repository().get(ID,"manual")?}),
                    )?,
                )?;
                return Ok(());
            }
        }
        anyhow::ensure!(
            started.elapsed() < Duration::from_secs(5),
            "no stable selectable label: {seen:?}"
        );
    }
}
async fn reach_setting(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        let pair = cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            a.get(id).and_then(|v| v.first()).copied().zip(
                a.get("plug-modal-settings-card-body-scroll")
                    .and_then(|v| v.first())
                    .copied(),
            )
        })?;
        if let Some((field, clip)) = pair {
            let y = field[1] + field[3] * 0.5;
            let top = clip[1];
            let bottom = top + clip[3];
            if y > top + 2. && y < bottom - 2. {
                return Ok(());
            }
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(
                            px(clip[0] + clip[2] * 0.5),
                            px((top + bottom) * 0.5),
                        ),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(
                            px(0.),
                            px(if y > bottom { -130. } else { 130. }),
                        )),
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
        }
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    anyhow::bail!("unreachable settings control {id}")
}
struct FormView(twilight_ui::workspaces::settings_workspace::PluginSettingsFormModel);
impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<ActiveThemeState>().palette;
        div()
            .id("fixture-form-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(gpui::rgb(0x17181a))
            .child(
                div()
                    .w_full()
                    .p(px(24.))
                    .bg(gpui::rgb(0x17181a))
                    .text_color(p.fg)
                    .font(gpui::Font {
                        family: p.font_family.clone(),
                        fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                            "MiSans".into(),
                            "Microsoft YaHei UI".into(),
                        ])),
                        ..Default::default()
                    })
                    .text_size(px(14.))
                    .line_height(gpui::relative(1.65))
                    .child(
                        div()
                            .text_size(px(18.))
                            .line_height(gpui::relative(1.18))
                            .font_weight(gpui::FontWeight::BOLD)
                            .mb(px(4.))
                            .child("VoiceHub 音源"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(gpui::relative(1.65))
                            .text_color(gpui::rgb(0xa1a3ab))
                            .mb(px(18.))
                            .child("配置 VoiceHub 站点地址、默认音质，并检测各音源是否可用"),
                    )
                    .child(
                        twilight_ui::workspaces::settings_workspace::PluginSettingsFormView::new(
                            "source-panel",
                            self.0.clone(),
                        )
                        .w_full(),
                    ),
            )
    }
}
async fn primary(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|a,w,cx|{a.set_active_tool(Some(TitleBarTool::Settings),cx);a.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::System,Some("plugin-settings".into())),w,cx);a.handle_settings_domain_event(super::settings_controller::Event::System(twilight_ui::workspaces::settings_workspace::SystemSettingsCommand::TogglePluginSettings(true)),w,cx);})?;
    let read = |cx: &mut AsyncApp| {
        h.update(cx, |a, _, _| {
            a.shared
                .lock()
                .unwrap()
                .settings_workspace
                .plugin_forms
                .iter()
                .find(|f| f.plugin_id == VOICE && f.fields.len() == 7)
                .cloned()
        })
    };
    wait(cx, "real settings workspace form", |cx| {
        Ok(read(cx)?.is_some())
    })
    .await?;
    let form = read(cx)?.unwrap();
    let m = cx.update(|cx| {
        let mut o = main_window_options(cx);
        o.show = false;
        o.focus = false;
        o.titlebar = None;
        cx.open_window_sync(o, |_, cx| cx.new(|_| FormView(form)))
    })?;
    m.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1000., 720.)
    })??;
    super::navigation_motion_probe::resize(m, 1000., 720., cx).await?;
    cx.background_executor()
        .timer(Duration::from_millis(420))
        .await;
    cx.update_window(m.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?
            .save(out.join("voicehub-main-form.png"))?;
        Ok::<_, anyhow::Error>(())
    })??;
    cx.update_window(m.into(), |_, w, cx| {
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(320.), px(575.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-900.))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    cx.background_executor()
        .timer(Duration::from_millis(220))
        .await;
    cx.update_window(m.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);let s=w.viewport_size();anyhow::ensure!(s.width.as_f32()==1000.&&s.height.as_f32()==720.);w.render_to_image()?.save(out.join("voicehub-main-bottom.png"))?;
        fs::write(out.join("form-viewport.json"),serde_json::to_vec_pretty(&json!({"width":s.width.as_f32(),"height":s.height.as_f32(),"dpi":w.scale_factor(),"panels":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(k,_)|k.contains(VOICE)).collect::<std::collections::BTreeMap<_,_>>() }))?)?;
        w.remove_window();Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn model(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(cx,|a,_,cx|{
        let s=a.shared.lock().unwrap();let Some((id,p))=&s.command_page else{return Value::Null};let p=p.read(cx);
        let (state,body)=match &p.state{Status::Running=>("running",""),Status::Idle=>("idle",""),Status::Output(s)=>("result",s.as_str()),Status::Failed(s)=>("error",s.as_str())};
        json!({"route":id,"state":state,"body":body,"tool":format!("{:?}",s.active_tool),"selected":a.shell.read(cx).model.active_page_id})
    })?)
}
fn form() -> Option<twilight_shell::hub_pages::PluginSettingsModalState> {
    let o = super::plugins_controller::PLUGIN_OVERLAY_STORE.read();
    match o.active_modal.as_ref() {
        Some(PluginModalState::Settings(s)) if s.plugin_id == VOICE => Some(s.clone()),
        _ => None,
    }
}
async fn wait(
    cx: &mut AsyncApp,
    name: &str,
    mut pred: impl FnMut(&mut AsyncApp) -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    let begin = Instant::now();
    while !pred(cx)? {
        anyhow::ensure!(
            begin.elapsed() < Duration::from_secs(14),
            "{name} timed out"
        );
        cx.background_executor()
            .timer(Duration::from_millis(36))
            .await;
    }
    Ok(())
}
async fn shot(h: H, cx: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(340))
        .await;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        anyhow::ensure!(
            w.is_visible()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
const JS: &str = r#"export async function activate(context) {
const ui=context.twilight.ui,settings=context.settings;
for (const [id,kind,title,auto,icon] of [['manual','sidebarPage','曲目笔记',false,'pi pi-bookmark'],['auto','localSidebarItem','最近一次整理',true,'pi pi-folder-open']]){
 const command='cards.'+id;
 await ui.register({id,kind,title,command,autoLoad:auto,icon,description:id==='manual'?'查看或重试这次曲库整理。':'每次打开时读取已保存的记录。'});
 ui.onCommand(command,async payload=>{const n=Number(await settings.get(id)||0)+1;await settings.set(id,n);
 if(id==='manual'&&n===1){await new Promise(r=>setTimeout(r,1150));throw Error('上一次整理记录暂不可读');}
 return {pageId:payload.pageId,source:payload.source,visits:n,note:id==='auto'?'原始记录仍保存在插件中':'从上次保存继续'};});
}
}"#;
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_PLUGIN_PRECISION").is_some(){return super::plugin_precision_probe::run(out)}
    fs::create_dir_all(&out)?;
    let restored = std::env::var_os("TWILIGHT_GPUI_VOICEHUB_REOPEN").map(PathBuf::from);
    let reopen = restored.is_some();
    let data = restored.unwrap_or_else(|| out.join("profile"));
    fs::create_dir_all(&data)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &data);
    }
    let pkg = std::env::var_os("TWILIGHT_GPUI_VOICEHUB_PACKAGE").map(PathBuf::from);
    let real = pkg.is_some();
    anyhow::ensure!(!reopen || real);
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&data, None);
    let empty = out.join("bundled");
    fs::create_dir_all(&empty)?;
    cfg.bundled_plugins_dir = Some(empty);
    let rt = TwilightRuntime::new(cfg)?;
    if let Some(input) = std::env::var_os("TWILIGHT_GPUI_PLUGIN_ACTIVATION_ONLY") {
        let input = PathBuf::from(input);
        let manifest: Value = serde_json::from_slice(&fs::read(input.join("plugin.json"))?)?;
        let id = manifest["id"].as_str().unwrap_or("");
        anyhow::ensure!(matches!(
            id,
            "com.sh1rotr1.powerpulse" | "com.twilightecho.assistant.echo"
        ));
        rt.app().update_settings(|s| {
            s.developer_mode = true;
            s.onboarding_completed = true;
        })?;
        let activation = tokio::runtime::Runtime::new()?.block_on(async {
            rt.plugin_manager()
                .install_dev_directory(&input, true)
                .await
                .map_err(|e| format!("install: {e}"))?;
            rt.plugin_manager()
                .discover_plugins()
                .await
                .map_err(|e| format!("discover: {e}"))?;
            rt.plugin_manager()
                .ensure_plugin_active(id)
                .await
                .map_err(|e| format!("activate: {e}"))?;
            Ok::<_, String>(())
        });
        fs::write(
            out.join("activation.json"),
            serde_json::to_vec_pretty(
                &json!({"id":id,"version":manifest["version"],"experiences":manifest["contributes"]["experiences"],"active":activation.is_ok(),"error":activation.err()}),
            )?,
        )?;
        return Ok(());
    }
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.developer_mode = true;
        s.watch_library = false;
        s.navigation_pages.order = vec![
            format!("plugin:{ID}:manual"),
            format!("plugin:{ID}:auto"),
            "local-home".into(),
        ];
    })?;
    let local = if let Some(p) = pkg {
        p
    } else {
        let p = out.join("cards-plugin");
        fs::create_dir_all(&p)?;
        fs::write(
            p.join("plugin.json"),
            serde_json::to_vec(
                &json!({"id":ID,"name":"曲库笔记","version":"1.0.0","main":"index.mjs","description":"Command page fixture","engines":{"twilightEcho":">=0.1.0"},"type":["ui"],"permissions":["ui:inject","settings"],"apiVersion":4,"author":"Twilight QA","license":"MIT"}),
            )?,
        )?;
        fs::write(p.join("index.mjs"), JS)?;
        p
    };
    let tokio = tokio::runtime::Runtime::new()?;
    tokio.block_on(async {
        if real && !reopen {
            rt.plugin_manager().settings_repository().set(
                VOICE,
                "baseUrl",
                json!("http://127.0.0.1:0"),
                false,
            )?;
        }
        if !reopen {
            rt.plugin_manager()
                .install_dev_directory(&local, true)
                .await?;
        }
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager()
            .ensure_plugin_active(if real { VOICE } else { ID })
            .await?;
        let ui = rt.list_plugin_ui_contributions().await;
        if real {
            let entry = ui
                .iter()
                .find(|c| c.plugin_id == VOICE && c.command.is_some())
                .ok_or_else(|| anyhow::anyhow!("installed VoiceHub has no panel command"))?;
            let raw = rt
                .invoke_plugin_command(
                    VOICE,
                    entry.command.as_deref().unwrap(),
                    &[json!({"source":"settingsPanel","pageId":entry.id})],
                )
                .await?;
            fs::write(out.join("raw-form.json"), serde_json::to_vec_pretty(&raw)?)?;
        }
        anyhow::ensure!(
            ui.iter()
                .any(|c| c.plugin_id == if real { VOICE } else { ID }),
            "actual plugin did not register a contribution"
        );
        fs::write(
            out.join("contributions.json"),
            serde_json::to_vec_pretty(&ui)?,
        )?;
        Ok::<_, anyhow::Error>(())
    })?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.focus = false;
                    o.show = false;
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                h.update(cx, |a, w, cx| {
                    crate::capture::present_motion_fixture(w, 1040., 720.)?;
                    a.shell.update(cx, |s, cx| {
                        s.model.menu_open = true;
                        cx.notify();
                    });
                    a.handle_plugins_domain_event(
                        super::plugins_controller::Event::HydratePlugins,
                        cx,
                    );
                    Ok::<_, anyhow::Error>(())
                })??;
                super::drawer_motion_probe::resize(h, cx).await?;
                let mut evidence = serde_json::Map::new();
                if !real {
                    let man = format!("plugin-page:{ID}:manual");
                    let auto = format!("plugin-page:{ID}:auto");
                    wait(cx, "projected", |cx| {
                        Ok(h.update(cx, |a, _, cx| {
                            a.shell.read(cx).model.pages.iter().any(|e| e.id == man)
                        })?)
                    })
                    .await?;
                    first_manual_hit(h, &format!("nav-item-{man}"), &rt, &out, cx).await?;
                    wait(cx, "manual without auto-run", |cx| {
                        Ok(model(h, cx)?["state"] == "idle")
                    })
                    .await?;
                    shot(h, cx, &out, "00-idle").await?;
                    evidence.insert("idle".into(), model(h, cx)?);
                    click(h, "plugin-page-run", cx)?;
                    wait(cx, "busy before failure", |cx| {
                        Ok(model(h, cx)?["state"] == "running")
                    })
                    .await?;
                    shot(h, cx, &out, "00b-loading").await?;
                    wait(cx, "truthful error", |cx| {
                        Ok(model(h, cx)?["state"] == "error")
                    })
                    .await?;
                    shot(h, cx, &out, "01-error").await?;
                    evidence.insert("error".into(), model(h, cx)?);
                    click(h, "plugin-page-retry", cx)?;
                    wait(cx, "retry result", |cx| {
                        Ok(model(h, cx)?["state"] == "result")
                    })
                    .await?;
                    let m = model(h, cx)?;
                    let data: Value = serde_json::from_str(m["body"].as_str().unwrap())?;
                    anyhow::ensure!(
                        data["source"] == "sidebarPage"
                            && data["pageId"] == "manual"
                            && data["visits"] == 2
                            && m["selected"] == man
                            && m["tool"] == "None"
                    );
                    shot(h, cx, &out, "02-result").await?;
                    evidence.insert("retried".into(), m);
                    if std::env::var_os("TWILIGHT_GPUI_PLUGIN_RECOVERY_ONLY").is_some() {
                        anyhow::ensure!(
                            evidence["error"]["body"] == "上一次整理记录暂不可读",
                            "exception wrapper leaked into the user message"
                        );
                        let console = super::plugins_controller::PLUGIN_OVERLAY_STORE
                            .read()
                            .console
                            .clone();
                        anyhow::ensure!(
                            console.entries.iter().any(|r| r.source == ID
                                && r.message.contains("plugin://index.mjs")
                                && r.message.contains("上一次整理记录暂不可读")),
                            "developer diagnostics lost the full exception"
                        );
                        fs::write(
                            out.join("result.json"),
                            serde_json::to_vec_pretty(&evidence)?,
                        )?;
                        return Ok::<_, anyhow::Error>(());
                    }
                    click(h, &format!("nav-item-{auto}"), cx)?;
                    wait(cx, "auto result", |cx| {
                        Ok(model(h, cx)?["body"]
                            .as_str()
                            .is_some_and(|s| s.contains("localSidebarItem")))
                    })
                    .await?;
                    let m = model(h, cx)?;
                    let data: Value = serde_json::from_str(m["body"].as_str().unwrap())?;
                    anyhow::ensure!(data["pageId"] == "auto" && data["visits"] == 1);
                    shot(h, cx, &out, "03-auto").await?;
                    evidence.insert("auto".into(), m);
                    click(h, "plugin-page-refresh", cx)?;
                    wait(cx, "refreshed", |cx| {
                        Ok(model(h, cx)?["body"]
                            .as_str()
                            .is_some_and(|s| s.contains("\"visits\": 2")))
                    })
                    .await?;
                    click(h, &format!("nav-item-{man}"), cx)?;
                    wait(cx, "returned idle", |cx| {
                        Ok(model(h, cx)?["state"] == "idle")
                    })
                    .await?;
                    evidence.insert("reopened".into(), model(h, cx)?);
                } else {
                    primary(h, &out, cx).await?;
                    h.update(cx, |a, _, cx| {
                        a.set_active_tool(Some(TitleBarTool::Plugins), cx);
                        a.handle_plugin_action(PluginAction::OpenPluginSettings(VOICE.into()), cx);
                    })?;
                    wait(cx, "real form", |_| {
                        Ok(form().is_some_and(|s| s.form.is_some()))
                    })
                    .await?;
                    if reopen {
                        let value = form().unwrap().form.unwrap().values["baseUrl"].clone();
                        anyhow::ensure!(
                            value == "http://127.0.0.1:9",
                            "cold storage lost the supplied endpoint: {value}"
                        );
                        let stored = rt
                            .plugin_manager()
                            .settings_repository()
                            .get(VOICE, "baseUrl")?;
                        anyhow::ensure!(
                            stored.as_ref() == Some(&value),
                            "display did not match isolated persisted settings"
                        );
                        shot(h, cx, &out, "voicehub-cold").await?;
                        fs::write(
                            out.join("result.json"),
                            serde_json::to_vec_pretty(&json!({"coldReopen":true,"stored":value}))?,
                        )?;
                        return Ok::<_, anyhow::Error>(());
                    }
                    let current = form().unwrap().form.unwrap();
                    anyhow::ensure!(
                        current.groups.len() == 7 && current.required.contains(&"baseUrl".into())
                    );
                    shot(h, cx, &out, "voicehub-initial").await?;
                    evidence.insert("groups".into(), json!(current.groups));
                    evidence.insert("required".into(), json!(current.required));
                    reach_setting(h, "plug-set-field-baseUrl", cx).await?;
                    click(h, "plug-set-field-baseUrl", cx)?;
                    cx.update_window(h.into(), |_, w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-a").unwrap(), cx);
                        w.dispatch_keystroke(gpui::Keystroke::parse("backspace").unwrap(), cx);
                    })?;
                    wait(cx, "empty URL", |_| {
                        Ok(form()
                            .and_then(|s| s.form)
                            .is_some_and(|f| f.values["baseUrl"] == ""))
                    })
                    .await?;
                    click(h, "plug-settings-save", cx)?;
                    wait(cx, "required URL", |_| {
                        Ok(form()
                            .and_then(|s| s.error)
                            .is_some_and(|e| e.starts_with("请填写")))
                    })
                    .await?;
                    shot(h, cx, &out, "voicehub-required").await?;
                    evidence.insert("validation".into(), json!(form().unwrap().error));
                    reach_setting(h, "plug-set-field-baseUrl", cx).await?;
                    click(h, "plug-set-field-baseUrl", cx)?;
                    cx.update_window(h.into(), |_, w, cx| {
                        let mut k = gpui::Keystroke::parse("a").unwrap();
                        k.key_char = Some("ftp://not-a-voicehub-endpoint.invalid".into());
                        w.dispatch_keystroke(k, cx);
                    })?;
                    wait(cx, "unsaved scheme", |_| {
                        Ok(form().and_then(|s| s.form).is_some_and(|f| {
                            f.values["baseUrl"] == "ftp://not-a-voicehub-endpoint.invalid"
                        }))
                    })
                    .await?;
                    reach_setting(h, "plug-set-action-connectionTest", cx).await?;
                    click(h, "plug-set-action-connectionTest", cx)?;
                    wait(cx, "real plugin rejected URL scheme", |_| {
                        Ok(form()
                            .and_then(|s| s.notice)
                            .is_some_and(|s| s.contains("http 或 https")))
                    })
                    .await?;
                    evidence.insert("pluginValidation".into(), json!(form().unwrap().notice));
                    shot(h, cx, &out, "voicehub-plugin-error").await?;
                    reach_setting(h, "plug-set-field-baseUrl", cx).await?;
                    click(h, "plug-set-field-baseUrl", cx)?;
                    cx.update_window(h.into(), |_, w, cx| {
                        let mut k = gpui::Keystroke::parse("a").unwrap();
                        w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-a").unwrap(), cx);
                        k.key_char = Some("http://127.0.0.1:9/".into());
                        w.dispatch_keystroke(k, cx);
                    })?;
                    wait(cx, "typed URL", |_| {
                        Ok(form()
                            .and_then(|s| s.form)
                            .is_some_and(|f| f.values["baseUrl"] == "http://127.0.0.1:9/"))
                    })
                    .await?;
                    click(h, "plug-settings-save", cx)?;
                    wait(cx, "plugin normalized URL", |_| {
                        Ok(form()
                            .and_then(|s| s.form)
                            .is_some_and(|f| f.values["baseUrl"] == "http://127.0.0.1:9"))
                    })
                    .await?;
                    shot(h, cx, &out, "voicehub-saved").await?;
                    evidence.insert(
                        "stored".into(),
                        json!(form().unwrap().form.unwrap().values["baseUrl"]),
                    );
                    h.update(cx, |a, _, cx| {
                        a.handle_plugin_action(PluginAction::ClosePluginModal, cx)
                    })?;
                    h.update(cx, |a, _, cx| {
                        a.handle_plugin_action(PluginAction::OpenPluginSettings(VOICE.into()), cx)
                    })?;
                    wait(cx, "reopen value", |_| {
                        Ok(form()
                            .and_then(|s| s.form)
                            .is_some_and(|f| f.values["baseUrl"] == "http://127.0.0.1:9"))
                    })
                    .await?;
                    evidence.insert("reopened".into(), json!(true));
                }
                fs::write(
                    out.join("result.json"),
                    serde_json::to_vec_pretty(&evidence)?,
                )?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *result.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no result"))?
}
