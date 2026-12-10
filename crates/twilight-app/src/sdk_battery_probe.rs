use super::super::super::*;
use super::{H, shot, wait};
use gpui::{AsyncApp, BorrowAppContext};
use serde_json::{Value, json};
use std::path::Path;
use twilight_pages::dialogs::ExperienceFlyoutContent;
use twilight_shell::side_menu::{SidebarWidgetKind, SidebarWidgetsState};
const ID: &str = "com.example.sidebar-battery";
fn setup(out: &Path, altered: bool) -> anyhow::Result<Arc<TwilightRuntime>> {
    let profile = out.join("profile");
    fs::create_dir_all(&profile)?;
    unsafe { std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile) }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    let bundle = out.join("bundled");
    fs::create_dir_all(&bundle)?;
    cfg.bundled_plugins_dir = Some(bundle);
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.developer_mode = true;
        s.watch_library = false;
    })?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/sidebar-widget");
    let installed = if altered {
        let path = out.join("changed-widget");
        fs::create_dir_all(path.join("ui"))?;
        fs::copy(source.join("plugin.json"), path.join("plugin.json"))?;
        for name in ["index.html", "widget.js", "widget.css"] {
            fs::copy(source.join("ui").join(name), path.join("ui").join(name))?;
        }
        let p = path.join("ui/widget.js");
        fs::write(
            &p,
            fs::read_to_string(&p)? + "\n// User's customized example\n",
        )?;
        path
    } else {
        source
    };
    tokio::runtime::Runtime::new()?.block_on(async {
        rt.plugin_manager()
            .install_dev_directory(&installed, true)
            .await?;
        rt.plugin_manager().discover_plugins().await?;
        let desc = rt
            .plugin_manager()
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == ID)
            .ok_or_else(|| anyhow::anyhow!("no installation"))?;
        let exp = rt
            .plugin_manager()
            .list_experiences()
            .await
            .into_iter()
            .find(|(id, e)| id == ID && e.id == "battery")
            .ok_or_else(|| anyhow::anyhow!("no installed battery experience"))?
            .1;
        anyhow::ensure!(
            twilight_core::hub::hub_plugins::is_sdk_sidebar_battery(&desc, &exp) != altered,
            "package identity"
        );
        Ok::<_, anyhow::Error>(())
    })?;
    Ok(rt)
}
fn wire(cx: &App, which: &str) -> Value {
    cx.global::<twilight_ui::audit::NativeUiAudit>()
        .values
        .get(&format!("sdk-battery-{which}"))
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}
fn find(cx: &App, id: &str) -> Option<[f32; 4]> {
    cx.global::<twilight_ui::audit::NativeUiAudit>()
        .elements
        .get(id)?
        .first()
        .copied()
}
fn sample(h: H, out: &Path, name: &str, which: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    shot(h, cx, out, name)?;
    let state=h.update(cx,|a,w,cx|json!({"label":name,"widget":wire(cx,which),"card":find(cx,"sidebar-widgets-installed"),"toggle":find(cx,"sidebar-widget-toggle-0"),"refresh":find(cx,&format!("sdk-battery-{which}-refresh")),"flyout":a.dialogs_host.read(cx).model.experience_flyout_open,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scale":w.scale_factor()}))?;
    Ok(state)
}
fn navigation_mode(h: H, rail: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, w, cx| {
        // Same root presentation mode observed by SidebarWidgets.vue, without changing its tone.
        let mut theme = ActiveThemeState::for_window(w, cx).unwrap().clone();
        theme
            .runtime
            .modes
            .navigation
            .get_or_insert_with(Default::default)
            .style = Some(if rail { twilight_theme::ThemeNavigationStyle::Rail }
                else { twilight_theme::ThemeNavigationStyle::Expanded });
        ActiveThemeState::set_window_theme(w.window_handle().window_id(), theme.clone(), cx);
        cx.set_global(theme);
        a.shell.update(cx, |s, cx| {
            s.model.menu_open = true;
            cx.notify()
        });
        w.refresh();
    })?;
    Ok(())
}
pub fn run(out: PathBuf, altered: bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let rt = setup(&out, altered)?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
 cx.spawn(async move|cx|{let work=async{
  let h=cx.update(|cx|{let mut o=main_window_options(cx);o.focus=false;o.show=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
  h.update(cx,|a,w,cx|{crate::capture::present_motion_fixture(w,1040.,720.)?;a.shell.update(cx,|s,cx|{s.model.menu_open=true;cx.notify();});a.refresh_sidebar_widgets(cx);Ok::<_,anyhow::Error>(())})??;
  cx.background_executor().timer(Duration::from_millis(150)).await;super::super::super::drawer_motion_probe::resize(h,cx).await?;
  wait(h,cx,"installed sidebar contribution",|_,cx|cx.try_global::<SidebarWidgetsState>().is_some_and(|s|s.entries.iter().any(|e|e.plugin_id==ID&&e.widget_id=="battery"&&e.height_px==128.))).await?;
  cx.background_executor().timer(Duration::from_millis(320)).await;let mut evidence=Vec::new();
  if altered {anyhow::ensure!(cx.update(|cx|matches!(cx.global::<SidebarWidgetsState>().entries.first().map(|e|&e.body),Some(SidebarWidgetKind::HtmlPlaceholder{..}))));evidence.push(sample(h,&out,"changed-inline","inline",cx)?);}
  else{
   wait(h,cx,"initial readings",|_,cx|wire(cx,"inline")["levels"]==json!([100,44,86])).await?;evidence.push(sample(h,&out,"00-embedded","inline",cx)?);
   super::super::super::drawer_motion_probe::click(h,"sdk-battery-inline-refresh",cx)?;wait(h,cx,"refresh",|_,cx|wire(cx,"inline")["levels"]==json!([100,43,86])).await?;evidence.push(sample(h,&out,"01-refresh","inline",cx)?);
   h.update(cx,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetThemeMode("pureWhite".into())))))?;
   wait(h,cx,"host appearance",|_,cx|wire(cx,"inline")["tone"]=="light"&&wire(cx,"inline")["levels"][1]==43).await?;evidence.push(sample(h,&out,"02-appearance","inline",cx)?);
   super::super::super::drawer_motion_probe::click(h,"sidebar-widget-toggle-0",cx)?;wait(h,cx,"collapsed",|_,cx|find(cx,"sidebar-widgets-installed").is_some_and(|r|r[3]<48.)).await?;evidence.push(sample(h,&out,"03-collapsed","inline",cx)?);
   super::super::super::drawer_motion_probe::click(h,"sidebar-widget-toggle-0",cx)?;wait(h,cx,"remount resets document",|_,cx|find(cx,"sidebar-widgets-installed").is_some_and(|r|r[3]>=160.)&&wire(cx,"inline")["levels"][1]==44).await?;evidence.push(sample(h,&out,"04-reopened","inline",cx)?);
  }
  navigation_mode(h,true,cx)?;wait(h,cx,"rail",|_,cx|find(cx,"sidebar-widgets-installed").is_some_and(|r|r[2]<100.)).await?;if !altered{evidence.push(sample(h,&out,"05-rail","inline",cx)?);}
  super::super::super::drawer_motion_probe::click(h,"sidebar-widget-toggle-0",cx)?;
  wait(h,cx,"selected flyout body",|a,cx|{let d=&a.dialogs_host.read(cx).model;d.experience_flyout_open&& if altered{matches!(d.experience_flyout.content,ExperienceFlyoutContent::HtmlBridge{..})}else{matches!(d.experience_flyout.content,ExperienceFlyoutContent::SdkBattery)&&wire(cx,"flyout")["levels"][1]==44}}).await?;
  cx.background_executor().timer(Duration::from_millis(300)).await;evidence.push(sample(h,&out,if altered{"changed-flyout"}else{"06-flyout"},"flyout",cx)?);
  if !altered{super::super::super::drawer_motion_probe::click(h,"sdk-battery-flyout-refresh",cx)?;wait(h,cx,"flyout reading",|_,cx|wire(cx,"flyout")["levels"][1]==43).await?;evidence.push(sample(h,&out,"07-flyout-refresh","flyout",cx)?);}
  super::super::super::drawer_motion_probe::click(h,"exp-flyout-close",cx)?;wait(h,cx,"flyout dismissed",|a,cx|!a.dialogs_host.read(cx).model.experience_flyout_open).await?;
  if !altered{
   let toggle="sidebar-widget-toggle-0";
   super::super::super::drawer_motion_probe::click(h,toggle,cx)?;wait(h,cx,"flyout before leaving rail",|a,cx|a.dialogs_host.read(cx).model.experience_flyout_open).await?;
   navigation_mode(h,false,cx)?;wait(h,cx,"rail released its flyout",|a,cx|!a.dialogs_host.read(cx).model.experience_flyout_open && find(cx,"sidebar-widgets-installed").is_some_and(|r|r[2]>150.) && wire(cx,"inline")["levels"][1]==44).await?;
   cx.background_executor().timer(Duration::from_millis(350)).await;evidence.push(sample(h,&out,"08-return-expanded","inline",cx)?);
   navigation_mode(h,true,cx)?;wait(h,cx,"second rail",|_,cx|find(cx,"sidebar-widgets-installed").is_some_and(|r|r[2]<100.)).await?;
   super::super::super::drawer_motion_probe::click(h,toggle,cx)?;wait(h,cx,"flyout before menu removal",|a,cx|a.dialogs_host.read(cx).model.experience_flyout_open).await?;
   h.update(cx,|a,w,cx|{a.handle_shell_action(ShellAction::ToggleMenu,w,cx);w.refresh();})?;
   wait(h,cx,"removed widget released its flyout",|a,cx|!a.shell.read(cx).model.menu_open && !a.dialogs_host.read(cx).model.experience_flyout_open).await?;
   cx.background_executor().timer(Duration::from_millis(350)).await;
   h.update(cx,|a,w,cx|{a.handle_shell_action(ShellAction::ToggleMenu,w,cx);w.refresh();})?;
   cx.background_executor().timer(Duration::from_millis(350)).await;
   super::super::super::drawer_motion_probe::click(h,toggle,cx)?;wait(h,cx,"flyout before plugin disable",|a,cx|a.dialogs_host.read(cx).model.experience_flyout_open).await?;
  }
  let copy=rt.clone();cx.background_executor().spawn(async move{tokio::runtime::Runtime::new()?.block_on(copy.set_plugin_enabled_and_sync(ID,false))?;Ok::<_,anyhow::Error>(())}).await?;
  h.update(cx,|a,_,cx|a.refresh_sidebar_widgets(cx))?;wait(h,cx,"disabled entry removed",|a,cx|!a.dialogs_host.read(cx).model.experience_flyout_open && cx.try_global::<SidebarWidgetsState>().is_some_and(|s|s.entries.iter().all(|e|e.plugin_id!=ID))).await?;
  fs::write(out.join("widget.json"),serde_json::to_vec_pretty(&evidence)?)?;Ok::<_,anyhow::Error>(())
 }.await;*result.lock().unwrap()=Some(work);cx.update(|cx|cx.quit());}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no result"))?
}
