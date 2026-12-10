use super::{drawer_motion_probe::click, *};
use gpui::AsyncApp;
use serde_json::json;
use std::path::Path;

const PLUGIN: &str = "com.example.navigation-pins";
const FIRST: &str = "plugin:com.example.navigation-pins:field";
const SECOND: &str = "plugin:com.example.navigation-pins:crate";
const ROUTE1: &str = "plugin-page:com.example.navigation-pins:field";
const ROUTE2: &str = "plugin-page:com.example.navigation-pins:crate";
type H = WindowHandle<TwilightDesktopApp>;
async fn settle(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(220))
        .await;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn shot(h: H, path: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(path)?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn fixture(out: &Path, restore: bool) -> anyhow::Result<Arc<TwilightRuntime>> {
    let profile = out.join("profile");
    std::fs::create_dir_all(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    // None discovers the distribution's NetEase package; this fixture starts without sources.
    let bundled=out.join("empty-bundled-plugins");
    fs::create_dir_all(&bundled)?;
    cfg.bundled_plugins_dir = Some(bundled);
    let ex = tokio::runtime::Runtime::new()?;
    ex.block_on(async{
        let rt=TwilightRuntime::new(cfg)?;
        if !restore {
            let source=out.join("sidebar-fixture");fs::create_dir_all(&source)?;
            fs::write(source.join("plugin.json"),serde_json::to_vec(&json!({
                "id":PLUGIN,"name":"Field Notes","version":"1.0.0","description":"Isolated navigation acceptance","author":"Twilight QA","license":"MIT","main":"index.js","type":["ui"],"apiVersion":4,"engines":{"twilightEcho":">=0.1.0"},"permissions":["ui:inject"]
            }))?)?;
            fs::write(source.join("index.js"),r#"export function activate(){
              twilight.ui.register({kind:"sidebarPage",id:"field",title:"声场笔记",description:"记录试听位置与版本",icon:"ph ph-headphones",command:"field.read"});
              twilight.ui.register({kind:"localSidebarItem",id:"crate",title:"唱片匣",description:"整理本机收藏",icon:"pi pi-bookmark",command:"crate.read"});
              twilight.ui.onCommand("field.read",()=>({title:"声场笔记",sections:[]}));
              twilight.ui.onCommand("crate.read",()=>({title:"唱片匣",sections:[]}));
            }"#)?;
            rt.app().update_settings(|s|{s.onboarding_completed=true;s.developer_mode=true;s.watch_library=false;s.navigation_pages.order=vec![FIRST.into(),SECOND.into(),"local-home".into()];s.navigation_pages.hidden=vec!["analytics".into(),"radio".into(),"network".into()];})?;
            rt.plugin_manager().install_dev_directory(&source,true).await?;
        }
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(PLUGIN).await?;
        let contributions=rt.list_plugin_ui_contributions().await;
        anyhow::ensure!(contributions.iter().filter(|p|p.plugin_id==PLUGIN).count()==2,"installed fixture failed to register: {contributions:?}");
        anyhow::ensure!(rt.plugin_manager().list_registered_providers().await.is_empty(),"unexpected source in isolated profile");
        Ok::<_,anyhow::Error>(rt)
    })
}
pub fn run(out: PathBuf, restore: bool, editor_only:bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let rt = fixture(&out, restore)?;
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
                h.update(cx, |v, w, cx| {
                    crate::capture::present_motion_fixture(w, 1040., 720.)?;
                    v.shell.update(cx, |s, cx| {
                        s.model.menu_open = true;
                        cx.notify()
                    });
                    v.handle_plugins_domain_event(
                        super::plugins_controller::Event::HydratePlugins,
                        cx,
                    );
                    Ok::<_, anyhow::Error>(())
                })??;
                super::drawer_motion_probe::resize(h, cx).await?;
                for _ in 0..70 {
                    if h.update(cx, |v, _, cx| {
                        v.shell.read(cx).model.pages.iter().any(|p| p.id == ROUTE1)
                    })? {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(90))
                        .await;
                }
                let check =
                    |h: H, cx: &mut AsyncApp, expected_hidden: bool| -> anyhow::Result<()> {
                        h.update(cx, |v, _, cx| {
                            let pages = &v.shell.read(cx).model.pages;
                            let first = pages
                                .iter()
                                .find(|p| p.id == ROUTE1)
                                .ok_or_else(|| anyhow::anyhow!("missing {ROUTE1}"))?;
                            let second = pages
                                .iter()
                                .find(|p| p.id == ROUTE2)
                                .ok_or_else(|| anyhow::anyhow!("missing {ROUTE2}"))?;
                            anyhow::ensure!(
                                !first.group_id.is_some()
                                    && second.group_id.is_none()
                                    && first.visible == !expected_hidden
                                    && second.visible
                            );
                            anyhow::ensure!(
                                first.custom_icon.as_deref() == Some("ph ph-headphones")
                                    && second.custom_icon.as_deref() == Some("pi pi-bookmark")
                            );
                            Ok::<_, anyhow::Error>(())
                        })?
                    };
                check(h, cx, restore)?;
                settle(h, cx).await?;
                shot(
                    h,
                    &out.join(if restore {
                        "03-reopened.png"
                    } else {
                        "00-installed.png"
                    }),
                    cx,
                )?;
                click(h, "nav-tool-edit-pages", cx)?;
                settle(h, cx).await?;
                let pages = h.update(cx, |v, _, cx| {
                    let d = &v.dialogs_host.read(cx).model;
                    anyhow::ensure!(d.active_dialog == Some(DialogKind::NavigationPages));
                    Ok::<_, anyhow::Error>(
                        d.navigation_editor
                            .catalog
                            .pages(twilight_core::AppLocale::ZhCn),
                    )
                })??;
                anyhow::ensure!(
                    pages
                        .iter()
                        .filter(|p| p.unavailable_reason.is_some())
                        .count()
                        == 4
                );
                fs::write(
                    out.join("definitions.json"),
                    serde_json::to_vec_pretty(&pages)?,
                )?;
                shot(
                    h,
                    &out.join(if restore {
                        "04-editor-restored.png"
                    } else {
                        "01-editor.png"
                    }),
                    cx,
                )?;
                if editor_only {return Ok(());}
                if !restore {
                    click(h, &format!("nav-down-{FIRST}"), cx)?;
                    settle(h, cx).await?;
                }
                click(h, &format!("nav-tog-{FIRST}"), cx)?;
                settle(h, cx).await?;
                click(h, "dlg-confirm", cx)?;
                settle(h, cx).await?;
                let saved = rt.app().settings().snapshot().navigation_pages;
                anyhow::ensure!(
                    saved.order[0] == SECOND
                        && saved.order[1] == FIRST
                        && saved.hidden.iter().any(|id| id == FIRST) == !restore,
                    "{saved:?}"
                );
                check(h, cx, !restore)?;
                shot(
                    h,
                    &out.join(if restore {
                        "05-shown.png"
                    } else {
                        "02-saved-hidden.png"
                    }),
                    cx,
                )?;
                if restore {
                    let r = rt.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let provider = Path::new(env!("CARGO_MANIFEST_DIR"))
                                .join("../../scripts/fixtures/discovery-provider");
                            tokio::runtime::Runtime::new()?.block_on(async {
                                r.plugin_manager()
                                    .install_dev_directory(&provider, true)
                                    .await?;
                                r.plugin_manager()
                                    .ensure_plugin_active("com.example.meridian")
                                    .await?;
                                Ok::<_, anyhow::Error>(())
                            })
                        })
                        .await?;
                    click(h, "nav-tool-edit-pages", cx)?;
                    settle(h, cx).await?;
                    h.update(cx, |v, _, cx| {
                        v.handle_plugins_domain_event(
                            super::plugins_controller::Event::HydratePlugins,
                            cx,
                        )
                    })?;
                    let mut changed = false;
                    for _ in 0..60 {
                        changed = h.update(cx, |v, _, cx| {
                            v.dialogs_host
                                .read(cx)
                                .model
                                .navigation_editor
                                .catalog
                                .pages(twilight_core::AppLocale::ZhCn)
                                .iter()
                                .any(|p| p.id == "streaming-home" && p.unavailable_reason.is_none())
                        })?;
                        if changed {
                            break;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(90))
                            .await;
                    }
                    anyhow::ensure!(changed, "installed provider not projected into open editor");
                    settle(h, cx).await?;
                    shot(h, &out.join("06-provider-available.png"), cx)?;
                    click(h, "dlg-cancel", cx)?;
                    settle(h, cx).await?;
                    click(h, &format!("nav-item-{ROUTE2}"), cx)?;
                    settle(h, cx).await?;
                    let mut selected=false;
                    for _ in 0..45{
                        selected=h.update(cx,|v,_,cx|v.shared.lock().unwrap().command_page.as_ref().is_some_and(|(id,p)|id==ROUTE2&&p.read(cx).entry.command.as_deref()==Some("crate.read")&&matches!(p.read(cx).state,super::plugin_route::Status::Idle)))?;
                        if selected {break} cx.background_executor().timer(Duration::from_millis(60)).await;
                    }
                    anyhow::ensure!(selected,"second entry did not open its own registered command");
                    shot(h, &out.join("07-plugin-route.png"), cx)?;
                }
                fs::write(
                    out.join(if restore { "restore.json" } else { "save.json" }),
                    serde_json::to_vec_pretty(&saved)?,
                )?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *result.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit())
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no result"))?
}
