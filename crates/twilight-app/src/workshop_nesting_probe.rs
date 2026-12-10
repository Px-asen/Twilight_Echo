//! A real author draft through the production Studio/store, shell titlebar,
//! pointer state, conditional resize and package lifecycle.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
async fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx)
    })?;
    cx.background_executor()
        .timer(Duration::from_millis(16))
        .await;
    Ok(())
}
async fn idle(h: H, cx: &mut AsyncApp, ms: u64) -> anyhow::Result<()> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        draw(h, cx).await?;
    }
    Ok(())
}
type ProbeFuture<'a,T=()> = std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<T>>+'a>>;
fn emit(h:H,e:Event,cx:&mut AsyncApp)->ProbeFuture<'_>{Box::pin(emit_inner(h,e,cx))}
async fn emit_inner(h: H, e: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, _| push_event(&a.event_queue, AppEvent::AppearanceDomainEvent(e)))?;
    idle(h, cx, 100).await
}
fn main_event(h:H,e:AppEvent,cx:&mut AsyncApp)->ProbeFuture<'_>{Box::pin(main_event_inner(h,e,cx))}
async fn main_event_inner(h: H, e: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, _| push_event(&a.event_queue, e))?;
    idle(h, cx, 200).await
}
fn read(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|a,w,cx|{
    let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();let prefix=format!("window:{:?}:",w.window_handle().window_id());
    let val=|key:&str|audit.values.get(&(prefix.clone()+key)).or_else(||audit.values.get(key)).and_then(|v|serde_json::from_str::<Value>(v).ok());
    let b=audit.elements.get(&(prefix.clone()+"tb-notifications")).or_else(||audit.elements.get("tb-notifications")).and_then(|v|v.first());
    let computed=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
    let props=computed.iter().filter(|(k,_)|k.starts_with(&prefix)&&(k.contains("notification-btn")||k.strip_prefix(&prefix).is_some_and(|c|c.starts_with("title-bar.")))).map(|(k,s)|(k.clone(),s.properties.clone())).collect::<std::collections::BTreeMap<_,_>>();
    let lock=a.shared.lock().unwrap();let m=&lock.appearance_workspace;
    json!({"motion":val("titlebar-transition-tb-notifications"),"state":val("titlebar-state-tb-notifications"),"box":b,"width":w.viewport_size().width.as_f32(),"expanded":a.shell.read(cx).model.notifications_open,"active":m.workshop_live_preview,"errors":m.workshop.diagnostics.errors,"errorMessage":m.source_error,"canApply":m.workshop.can_finish(),"notice":m.source_notice,"id":m.workshop.project.id,"styles":props})
 }).map_err(Into::into)
}
async fn until(
    h: H,
    cx: &mut AsyncApp,
    what: &str,
    ok: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    let t = Instant::now();
    loop {
        draw(h, cx).await?;
        let r = read(h, cx)?;
        if ok(&r) {
            return Ok(r);
        }
        if t.elapsed() > Duration::from_secs(10) {
            anyhow::bail!("{what}: {r}")
        }
    }
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let v = read(h, cx)?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&v)?,
    )?;
    cx.update_window(h.into(), |_, w, _| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn pointer(h: H, hover: bool, click: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = read(h, cx)?;
    let b = s["box"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("notification button not measured"))?;
    let p = if hover {
        gpui::point(
            px((b[0].as_f64().unwrap() + b[2].as_f64().unwrap() / 2.) as f32),
            px((b[1].as_f64().unwrap() + b[3].as_f64().unwrap() / 2.) as f32),
        )
    } else {
        gpui::point(px(15.), px(74.))
    };
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        if click {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
    })?;
    Ok(())
}
fn is_bg(s: &Value, css: &str) -> bool {
    s["motion"]["background"]
        .as_str()
        .is_some_and(|v| v.eq_ignore_ascii_case(css))
}
pub(super) fn exercise<'a>(h:H,rt:&'a Arc<TwilightRuntime>,out:&'a Path,source:&'a Value,cx:&'a mut AsyncApp)->ProbeFuture<'a>{
    // Keep the large author-project/event state out of titlebar_css::start's
    // startup frame. Boxing at the .await expression still builds it there.
    let task=exercise_inner(h,rt,out,source,cx);
    eprintln!("workshop probe: exercise future {} bytes",std::mem::size_of_val(&task));
    Box::pin(task)
}
async fn exercise_inner(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    source: &Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let project: WorkshopProject = serde_json::from_value(source["project"].clone())?;
    let css = project.css.clone();
    h.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1180., 727.)
    })??;
    crate::app_controller::navigation_motion_probe::resize(h, 1180., 727., cx).await?;
    idle(h, cx, 220).await?;
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    if source.get("workshopPanelContract") == Some(&Value::Bool(true)) {
        return compare_project_panel(h, rt, out, project, cx).await;
    }
    if source.get("workshopControlsContract") == Some(&Value::Bool(true)) {
        return compare_workshop_controls(h,rt,out,project,cx).await;
    }
    main_event(
        h,
        AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),
        cx,
    )
    .await?;
    let before = serde_json::to_value(rt.app().settings().snapshot().active_theme)?;
    emit(h, Event::WorkshopImported(Ok(project)), cx).await?;
    until(h, cx, "imported project", |s| s["canApply"] == true).await?;
    pointer(h, false, false, cx)?;
    idle(h, cx, 250).await?;
    snap(h, out, "baseline", cx)?;
    emit(
        h,
        Event::WorkshopSetCss("@import \"not-in-project.css\";".into()),
        cx,
    )
    .await?;
    until(h, cx, "unsafe import diagnostic", |s| {
        s["errors"].as_u64().is_some_and(|n| n > 0) && s["canApply"] == false
    })
    .await?;
    emit(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    emit(h, Event::WorkshopApply, cx).await?;
    let bad = read(h, cx)?;
    anyhow::ensure!(
        bad["active"] == false
            && before == serde_json::to_value(rt.app().settings().snapshot().active_theme)?,
        "invalid draft replaced the resident theme"
    );
    snap(h, out, "invalid", cx)?;
    emit(h, Event::WorkshopSetCss(css.clone()), cx).await?;
    until(h, cx, "recovered valid draft", |s| s["canApply"] == true).await?;
    let generation = h.update(cx, |a, _, _| a.appearance_domain.workshop_save_generation)?;
    emit(h, Event::WorkshopSaveDraft(generation), cx).await?;
    let id = h.update(cx, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .id
            .clone()
    })?;
    let disk: WorkshopProject = serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{id}.json")),
    )?)?;
    anyhow::ensure!(disk.css == css, "saved draft lost author spelling");
    emit(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    until(h, cx, "wide trial", |s| {
        s["active"] == true && is_bg(s, "#245b70ff")
    })
    .await?;
    if source["conic"] == true || source["gradientSpace"] == true {
        idle(h, cx, 260).await?;
    }
    snap(h, out, "trial-wide", cx)?;
    if source["feature"] == true {
        let trial = read(h, cx)?;
        let radius = trial["styles"]
            .as_object()
            .into_iter()
            .flatten()
            .find_map(|(k, props)| {
                k.ends_with("control-btn.notification-btn")
                    .then(|| props["border-top-left-radius"].as_str())
                    .flatten()
            });
        anyhow::ensure!(
            radius == Some("3px"),
            "unmapped scrollbar pseudo entered the supported branch: {radius:?}"
        );
        crate::app_controller::navigation_motion_probe::resize(h, 820., 727., cx).await?;
        until(h, cx, "feature-query media fallback", |s| {
            is_bg(s, "#62517aff")
        })
        .await?;
        snap(h, out, "narrow", cx)?;
        emit(h, Event::WorkshopToggleLivePreview(false), cx).await?;
        until(h, cx, "feature trial revoked", |s| {
            s["active"] == false && !is_bg(s, "#62517aff") && s["motion"]["moving"] != true
        })
        .await?;
        snap(h, out, "restored", cx)?;
        anyhow::ensure!(
            before == serde_json::to_value(rt.app().settings().snapshot().active_theme)?
        );
        fs::write(
            out.join("receipt.json"),
            serde_json::to_vec_pretty(
                &json!({"completed":true,"project":id,"savedCss":disk.css,"rendererScrollbarBranch":"no generated WebKit scrollbar","restored":before}),
            )?,
        )?;
        return Ok(());
    }
    pointer(h, true, false, cx)?;
    until(h, cx, "actual midtransition", |s| {
        s["motion"]["opacity"]
            .as_f64()
            .is_some_and(|a| a > 0.81 && a < 0.97)
            && s["motion"]["moving"] == true
    })
    .await?;
    snap(h, out, "hover-mid", cx)?;
    until(h, cx, "hover end", |s| {
        is_bg(s, "#d29140ff") && s["motion"]["moving"] == false
    })
    .await?;
    snap(h, out, "hover-end", cx)?;
    pointer(h, true, true, cx)?;
    until(
        h,
        cx,
        "notification center and expanded border painted",
        |s| {
            s["expanded"] == true
                && s["styles"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .any(|(k, props)| {
                        k.ends_with("control-btn.notification-btn")
                            && props["border-top-color"]
                                .as_str()
                                .and_then(twilight_theme::native_style::Color::parse)
                                == twilight_theme::native_style::Color::parse("#7846ba")
                    })
        },
    )
    .await?;
    snap(h, out, "expanded", cx)?;
    pointer(h, true, true, cx)?;
    idle(h, cx, 230).await?;
    pointer(h, false, false, cx)?;
    crate::app_controller::navigation_motion_probe::resize(h, 820., 727., cx).await?;
    until(h, cx, "narrow nested media", |s| is_bg(s, "#62517aff")).await?;
    if source["conic"] == true || source["gradientSpace"] == true {
        idle(h, cx, 260).await?;
    }
    snap(h, out, "narrow", cx)?;
    emit(h, Event::WorkshopToggleLivePreview(false), cx).await?;
    until(h, cx, "trial revoked", |s| {
        s["active"] == false && !is_bg(s, "#62517aff") && s["motion"]["moving"] != true
    })
    .await?;
    snap(h, out, "restored", cx)?;
    anyhow::ensure!(before == serde_json::to_value(rt.app().settings().snapshot().active_theme)?);
    emit(h, Event::WorkshopApply, cx).await?;
    until(h, cx, "installed and rendered", |s| {
        s["active"] == false && is_bg(s, "#62517aff")
    })
    .await?;
    let installed = serde_json::to_value(rt.app().settings().snapshot().active_theme)?;
    anyhow::ensure!(installed != before);
    snap(h, out, "installed", cx)?;
    let mut other = disk.clone();
    other.name = "独立空白草稿".into();
    other.css.clear();
    emit(h, Event::WorkshopImported(Ok(other)), cx).await?;
    until(h, cx, "left the saved editor", |s| s["id"] != id).await?;
    main_event(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    until(h, cx, "reopened saved project", |s| s["id"] == id).await?;
    anyhow::ensure!(
        h.update(cx, |a, _, _| a
            .shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .css
            .clone())?
            == css
    );
    snap(h, out, "reopened", cx)?;
    emit(h, Event::WorkshopUninstall, cx).await?;
    until(h, cx, "uninstalled", |s| {
        !is_bg(s, "#62517aff") && s["motion"]["moving"] != true
    })
    .await?;
    snap(h, out, "uninstalled", cx)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"project":id,"reopenedCss":css,"before":before,"installed":installed,"uninstalled":rt.app().settings().snapshot().active_theme,"rejected":bad,"completed":true}),
        )?,
    )?;
    Ok(())
}

fn compare_workshop_controls<'a>(h:H,rt:&'a Arc<TwilightRuntime>,out:&'a Path,project:WorkshopProject,cx:&'a mut AsyncApp)->ProbeFuture<'a>{
    let task=compare_workshop_controls_inner(h,rt,out,project,cx);
    eprintln!("workshop probe: control future {} bytes",std::mem::size_of_val(&task));
    Box::pin(task)
}
async fn compare_workshop_controls_inner(h:H,rt:&Arc<TwilightRuntime>,out:&Path,project:WorkshopProject,cx:&mut AsyncApp)->anyhow::Result<()> {
    use twilight_ui::workspaces::appearance_workspace::WorkshopTool;
    let id=project.id.clone();
    let dir=rt.app().paths().data_dir.join("theme-workshop/projects");fs::create_dir_all(&dir)?;
    fs::write(dir.join(format!("{id}.json")),serde_json::to_vec(&project)?)?;
    h.update(cx,|a,_,_|a.appearance_domain.workshop_projects.push(project))?;
    main_event(h,AppEvent::AppearancePreset(format!("workshop:{id}")),cx).await?;
    anyhow::ensure!(h.update(cx,|a,_,_|{
        let g=a.shared.lock().unwrap();
        g.appearance_workspace.active_part==AppearancePartId::Overview
            && !g.appearance_workspace.workshop_context_visible
    })?,"opening a saved project must select the overview without context tools");
    let mut rows=serde_json::Map::new();
    async fn pose(h:H,out:&Path,name:&str,cx:&mut AsyncApp)->anyhow::Result<Value>{
        let (value,raw)=cx.update_window(h.into(),|_,w,cx|{
            let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let feedback=a.values.iter().filter(|(k,_)|k.ends_with("-feedback")&&k.starts_with("appearance"))
                .map(|(k,v)|Ok((k.clone(),serde_json::from_str::<Value>(v)?))).collect::<anyhow::Result<serde_json::Map<_,_>>>()?;
            let geometry=a.elements.iter().filter(|(k,_)|k.starts_with("appearance")&& (k.contains("dock-part")||k.contains("export-tep")||k.contains("tab-Adjust")||k.contains("reset-cat")))
                .map(|(k,v)|(k.clone(),v.clone())).collect::<std::collections::BTreeMap<_,_>>();
            let hwnd=crate::capture::extract_window_hwnd(w).ok_or_else(||anyhow::anyhow!("control fixture HWND"))?;
            anyhow::ensure!(w.is_visible()&&unsafe{GetForegroundWindow()}!=hwnd);
            Ok::<_,anyhow::Error>((json!({"feedback":feedback,"geometry":geometry}),hwnd.0 as usize))
        })??;
        let path=out.join(format!("{name}.png"));
        cx.background_executor().spawn(async move {
            use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext,SetThreadDpiAwarenessContext};
            let hwnd=windows::Win32::Foundation::HWND(raw as *mut _);
            let previous=unsafe{SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd))};
            let result=crate::capture::capture_client_to_png(hwnd,&path);
            unsafe{SetThreadDpiAwarenessContext(previous)};
            result
        }).await?;
        Ok(value)
    }
    fn input(h:H,id:&str,kind:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
        cx.update_window(h.into(),|_,w,cx|{
            let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first()).copied().ok_or_else(||anyhow::anyhow!("unmeasured {id}"))?;
            let position=gpui::point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));
            let event=match kind{
                "down"=>PlatformInput::MouseDown(MouseDownEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),
                "up"=>PlatformInput::MouseUp(MouseUpEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),
                _=>PlatformInput::MouseMove(MouseMoveEvent{position,..Default::default()}),
            };w.dispatch_event(event,cx);Ok(())
        })?
    }
    fn key(h:H,key:&'static str,up:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
        cx.update_window(h.into(),|_,w,cx|{
            let keystroke=gpui::Keystroke::parse(key)?;
            let event=if up{PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke})}else{PlatformInput::KeyDown(gpui::KeyDownEvent{keystroke,is_held:false,prefer_character_input:false})};
            w.dispatch_event(event,cx);Ok(())
        })?
    }
    idle(h,cx,300).await?;
    let preview_started=Instant::now();
    loop {
        let ready=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements
            .get("appearance-native-state").and_then(|v|v.first()).is_some_and(|s|s[0]>0.&&s[3]==1.));
        if ready {break;}
        anyhow::ensure!(preview_started.elapsed()<Duration::from_secs(8),"control fixture preview never captured");
        idle(h,cx,40).await?;
    }
    // The preview's first scene precedes asynchronously uploaded CSS textures.
    idle(h,cx,400).await?;
    rows.insert("idle".into(),pose(h,out,"idle",cx).await?);
    let part="appearance-dock-part-overview";
    for (name,preference,ms) in [("full",twilight_core::MotionPreference::Full,160.),("reduced",twilight_core::MotionPreference::Reduced,120.),("off",twilight_core::MotionPreference::Off,0.)]{
        rt.app().update_settings(|s|s.motion_preference=preference)?;
        h.update(cx,|a,_,cx|a.sync_shell_chrome(cx))?;idle(h,cx,150).await?;
        input(h,part,"move",cx)?;idle(h,cx,150).await?;input(h,part,"down",cx)?;
        let t=Instant::now();let mut samples=Vec::new();let mut intermediate=None;
        while t.elapsed()<Duration::from_millis(230){
            draw(h,cx).await?;
            let mut value=cx.update(|cx|serde_json::from_str::<Value>(&cx.global::<twilight_ui::audit::NativeUiAudit>().values[&format!("{part}-feedback")]))?;
            value["elapsedMs"]=json!(t.elapsed().as_secs_f64()*1000.);
            if intermediate.is_none()&&value["moving"]==true {
                let image=cx.update_window(h.into(),|_,w,_|w.render_to_image())??;
                intermediate=Some(image);
                rows.insert(format!("{name}-pressed-mid"),value.clone());
            }
            samples.push(value);
        }
        let last=samples.last().unwrap();
        anyhow::ensure!(last["opacityMs"]==ms&&last["pressed"]==true&&(last["opacity"].as_f64().unwrap()-0.8).abs()<0.001,"{name}: {last}");
        anyhow::ensure!(ms==0.||samples.iter().any(|s|s["opacity"].as_f64().is_some_and(|v|v>0.8&&v<1.)),"no intermediate {name} frame");
        if ms==0.{anyhow::ensure!(samples.iter().all(|s|s["moving"]==false));}
        if let Some(image)=intermediate {image.save(out.join(format!("{name}-pressed-mid.png")))?;}
        rows.insert(format!("{name}-samples"),json!(samples));rows.insert(format!("{name}-pressed"),pose(h,out,&format!("{name}-pressed"),cx).await?);
        input(h,part,"up",cx)?;idle(h,cx,220).await?;
    }
    for k in ["tab","shift-tab"] {key(h,k,false,cx)?;key(h,k,true,cx)?;idle(h,cx,50).await?;}
    let focused=pose(h,out,"focus",cx).await?;
    anyhow::ensure!(focused["feedback"][format!("{part}-feedback")]["focusVisible"]==true,"focus ring: {focused}");rows.insert("focus".into(),focused);
    // The next part must also activate through the keyboard, with its original callback.
    key(h,"tab",false,cx)?;key(h,"tab",true,cx)?;key(h,"space",false,cx)?;key(h,"space",true,cx)?;idle(h,cx,180).await?;
    anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.active_part)?==AppearancePartId::InnerPanel);
    for tool in [WorkshopTool::Project,WorkshopTool::Assets,WorkshopTool::Layers,WorkshopTool::Parameters,WorkshopTool::Css]{
        emit(h,Event::WorkshopTool(Some(tool)),cx).await?;
        let before=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
        emit(h,Event::ResetCategory,cx).await?;
        anyhow::ensure!(before==h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?);
        let state=pose(h,out,&format!("reset-disabled-{tool:?}"),cx).await?;
        anyhow::ensure!(state["feedback"]["appearance-reset-cat-feedback"]["disabled"]==true);rows.insert(format!("reset-disabled-{tool:?}"),state);
    }
    emit(h,Event::WorkshopTool(Some(WorkshopTool::Context)),cx).await?;
    emit(h,Event::WorkshopTool(None),cx).await?;
    rows.insert("reset-enabled".into(),pose(h,out,"reset-enabled",cx).await?);
    anyhow::ensure!(rows["reset-enabled"]["feedback"]["appearance-reset-cat-feedback"]["disabled"]==false);
    h.update(cx,|a,_,cx|a.apply_theme_and_menu(a.preset_id,ThemeMode::Dark,false,cx))?;
    main_event(h,AppEvent::AppearancePreset(format!("workshop:{id}")),cx).await?;
    main_event(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
    cx.update_window(h.into(),|_,w,cx|{
        w.blur(cx);
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:gpui::point(px(15.),px(74.)),..Default::default()}),cx);
    })?;
    idle(h,cx,250).await?;rows.insert("dark".into(),pose(h,out,"dark",cx).await?);
    let part_x=|cx:&mut AsyncApp|cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements["appearance-dock-part-overview"][0][0]);
    let before=part_x(cx);
    input(h,"appearance-workshop-scrollbar","move",cx)?;
    input(h,"appearance-workshop-scrollbar","down",cx)?;
    input(h,"appearance-workshop-scrollbar","up",cx)?;
    idle(h,cx,120).await?;
    let after=part_x(cx);
    anyhow::ensure!(after<before-20.,"horizontal scrollbar did not move parts: {before} -> {after}");
    rows.insert("scrollbar".into(),pose(h,out,"scrollbar",cx).await?);
    fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"rows":rows}))?)?;
    Ok(())
}

/// Compare the panel's state across resize, explicitly using the *same* saved
/// author project and tool selections instead of the gradient fixture's import.
async fn compare_project_panel(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    project: WorkshopProject,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use twilight_ui::workspaces::appearance_workspace::WorkshopTool;
    let id = project.id.clone();
    let dir = rt.app().paths().data_dir.join("theme-workshop/projects");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join(format!("{id}.json")),
        serde_json::to_vec_pretty(&project)?,
    )?;
    h.update(cx, |a, _, _| {
        a.appearance_domain.workshop_projects.push(project)
    })?;
    main_event(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    async fn pose(
        h: H,
        out: &Path,
        id: &str,
        name: &str,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<Value> {
        idle(h, cx, 360).await?;
        let deadline = Instant::now();
        let preview = loop {
            let state = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("appearance-native-state").and_then(|v|v.first()).copied());
            if state.is_some_and(|s|s[0]>0. && s[3]==1.) { break state.unwrap(); }
            anyhow::ensure!(deadline.elapsed()<Duration::from_secs(8), "{name}: preview never captured: {state:?}");
            idle(h,cx,40).await?;
        };
        let dock=h.update(cx,|a,_,cx|a.shell.read(cx).model.title_center_pills.iter().map(|p|p.id.clone()).collect::<Vec<_>>())?;
        anyhow::ensure!(dock.iter().any(|id|id=="theme-apply") && !dock.iter().any(|id|id=="reset-preview"), "{name}: stale creator controls {dock:?}");
        let (panel, chosen) = h.update(cx, |a, _, _| {
            let s = a.shared.lock().unwrap();
            let m = &s.appearance_workspace;
            (
                m.workshop_tool.map(|p| format!("{p:?}")),
                m.workshop.project.id.clone(),
            )
        })?;
        anyhow::ensure!(id == chosen);
        anyhow::ensure!(
            panel.is_some() == (name == "open-pretrial"),
            "{name}: unexpected panel {panel:?}"
        );
        snap(h, out, name, cx)?;
        let s = read(h, cx)?;
        let geometry=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(k,_)|k.starts_with("appearance-native-")||matches!(k.as_str(),"appearance-preview-stage"|"appearance-page-title"|"appearance-page-header"|"appearance-tab-Adjust")||k.starts_with("titlebar-dock-")||k.starts_with("tb-cpill-")).map(|(k,v)|(k.clone(),v.clone())).collect::<std::collections::BTreeMap<_,_>>());
        Ok(json!({"project":chosen,"panel":panel,"width":s["width"],"trial":s["active"],"preview":preview,"dock":dock,"geometry":geometry}))
    }
    let mut rows = serde_json::Map::new();
    rows.insert(
        "selected-wide".into(),
        pose(h, out, &id, "selected-wide", cx).await?,
    );
    emit(h, Event::WorkshopTool(Some(WorkshopTool::Project)), cx).await?;
    rows.insert(
        "open-pretrial".into(),
        pose(h, out, &id, "open-pretrial", cx).await?,
    );
    emit(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    rows.insert(
        "open-wide".into(),
        pose(h, out, &id, "open-wide", cx).await?,
    );
    crate::app_controller::navigation_motion_probe::resize(h, 820., 727., cx).await?;
    rows.insert(
        "open-narrow".into(),
        pose(h, out, &id, "open-narrow", cx).await?,
    );
    emit(h, Event::WorkshopTool(None), cx).await?;
    rows.insert(
        "closed-narrow".into(),
        pose(h, out, &id, "closed-narrow", cx).await?,
    );
    crate::app_controller::navigation_motion_probe::resize(h, 1180., 727., cx).await?;
    rows.insert(
        "closed-wide".into(),
        pose(h, out, &id, "closed-wide", cx).await?,
    );
    crate::app_controller::navigation_motion_probe::resize(h, 820., 727., cx).await?;
    rows.insert(
        "closed-narrow-again".into(),
        pose(h, out, &id, "closed-narrow-again", cx).await?,
    );
    crate::app_controller::navigation_motion_probe::resize(h, 760., 727., cx).await?;
    rows.insert(
        "wrapped-footer".into(),
        pose(h, out, &id, "wrapped-footer", cx).await?,
    );
    crate::app_controller::navigation_motion_probe::resize(h, 760., 692., cx).await?;
    rows.insert(
        "minimum-window".into(),
        pose(h, out, &id, "minimum-window", cx).await?,
    );
    fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&rows)?)?;
    Ok(())
}
