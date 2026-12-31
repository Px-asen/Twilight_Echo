use super::*;
use gpui::{AsyncApp, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use serde_json::{Value, json};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow,IsWindowVisible};

type H = WindowHandle<TwilightDesktopApp>;

pub(super) async fn resize<T:gpui::Render>(h:WindowHandle<T>, width:f32, height:f32, cx:&mut AsyncApp)->anyhow::Result<()> {
    let (raw, scale)=cx.update_window(h.into(),|_,w,_| (crate::capture::extract_window_hwnd(w).unwrap().0 as usize,w.scale_factor()))?;
    let mut device=[(width*scale).round() as i32,(height*scale).round() as i32];
    let mut actual=[0.,0.];
    for _ in 0..3 {
        let [x,y]=device;
        // WM_SIZE must be delivered while the GPUI window is available, not while
        // borrowed by the caller performing the resize.
        cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(raw,x,y)}).await?;
        cx.update_window(h.into(),|_,w,cx|w.bounds_changed(cx))?;
        cx.background_executor().timer(Duration::from_millis(80)).await;
        actual=cx.update_window(h.into(),|_,w,_| [w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()])?;
        if (actual[0]-width).abs()<1. && (actual[1]-height).abs()<1. {return Ok(())}
        device[0]+=((width-actual[0])*scale).round() as i32;
        device[1]+=((height-actual[1])*scale).round() as i32;
    }
    anyhow::bail!("requested logical viewport {width}x{height}, rendered {actual:?}")
}

fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, id, false, cx)
}

fn pointer(h: H, id: &str, cancel: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = audit
            .elements
            .get(id)
            .and_then(|v| v.first())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "no {id}: {:?}",
                    audit
                        .elements
                        .keys()
                        .filter(|k| k.starts_with("nav-"))
                        .collect::<Vec<_>>()
                )
            })?;
        let p = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        let p = if cancel {
            gpui::point(px(480.), px(180.))
        } else {
            p
        };
        if cancel {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                cx,
            );
        }
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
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

async fn check_disclosures(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let draw = |cx: &mut AsyncApp, image: Option<&str>| {
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let y = |key: &str| a.elements.get(key).and_then(|rows| rows.first()).map(|r| r[1])
                .ok_or_else(|| anyhow::anyhow!("missing {key}"));
            let rows = [y("nav-group-local-library")?, y("nav-tool-import")?, y("nav-tool-edit-pages")?];
            if let Some(name) = image {
                w.render_to_image()?.save(out.join(format!("{name}.png")))?;
            }
            Ok::<_, anyhow::Error>(rows)
        })?
    };
    let narrow = draw(cx, Some("tools-clear"))?;
    resize(h, 1496., 720., cx).await?;
    let wide = draw(cx, Some("tools-aligned"))?;
    for i in [1, 2] {
        anyhow::ensure!(wide[i] - narrow[i] > 60., "footer did not return to bottom: {narrow:?} {wide:?}");
    }
    anyhow::ensure!(wide[2] > 660. && narrow[2] < 610., "footer overlap: {narrow:?} {wide:?}");
    let toggle = "nav-group-streaming";
    if h.update(cx, |v, _, cx| v.shell.read(cx).model.expanded_groups.iter().any(|g| g == "streaming"))? {
        click(h, toggle, cx)?;
        cx.background_executor().timer(Duration::from_millis(320)).await;
    }
    let closed = draw(cx, Some("group-closed"))?[0];
    let mut height = 0.;
    let mut series = Vec::new();
    for phase in ["expand", "collapse", "reverse"] {
        click(h, toggle, cx)?;
        let start = Instant::now();
        let mut samples = Vec::new();
        let mut reversed = false;
        let mut middle = None;
        loop {
            let y = draw(cx, None)?[0];
            samples.push(y);
            if height == 0. {
                height = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements.get("surface-motion-sidebar-group-streaming")
                    .and_then(|b| b.first()).map_or(0., |r| r[3]));
            }
            if y > closed + 0.5 && y < closed + height - 0.5 && middle.is_none() {
                if phase == "reverse" {
                    click(h, toggle, cx)?;
                    reversed = true;
                }
                middle = Some(cx.update_window(h.into(), |_, w, _| w.render_to_image())??);
            }
            let expected = if phase == "expand" { closed + height } else { closed };
            if middle.is_some() && (y - expected).abs() < 0.5 { break; }
            if start.elapsed() >= Duration::from_millis(1500) { break; }
            cx.background_executor().timer(Duration::from_millis(4)).await;
        }
        let end = draw(cx, Some(&format!("group-{phase}")))?[0];
        let expected = if phase == "expand" { closed + height } else { closed };
        let valid_end = height > 0. && (end - expected).abs() < 1.;
        anyhow::ensure!(valid_end && (phase != "reverse" || reversed), "{phase} ending at {end}, closed={closed}: {samples:?}");
        middle.ok_or_else(|| anyhow::anyhow!("no intermediate {phase} frame: {samples:?}"))?
            .save(out.join(format!("group-{phase}-mid.png")))?;
        series.push(json!({"phase":phase,"y":samples}));
    }
    fs::write(out.join("disclosures.json"), serde_json::to_vec_pretty(&json!({"narrow":narrow,"wide":wide,"height":height,"series":series}))?)?;
    resize(h, 1040., 720., cx).await?;
    Ok(())
}

async fn shoot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut frames = Vec::new();
    let mut reversed = false;
    loop {
        let (s, image)=cx.update_window(h.into(), |_,w,cx| {
            let hwnd=crate::capture::extract_window_hwnd(w).unwrap();
            anyhow::ensure!(unsafe{GetForegroundWindow()}!=hwnd && w.is_visible(),"fixture visibility: cached={} platform={} foreground={}", w.is_visible(), unsafe{IsWindowVisible(hwnd)}.as_bool(), unsafe{GetForegroundWindow()}==hwnd);
            let draw = |w: &mut gpui::Window, cx: &mut gpui::App| -> anyhow::Result<Value> {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.remove("navigation-marker");
                w.refresh();
                w.draw(cx).clear(cx);
                let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
                Ok(serde_json::from_str(&a.values["sidebar-motion"])?)
            };
            let mut sidebar = draw(w, cx)?;
            // The initial slide sample still paints the previous endpoint. A synchronous
            // full-window GPU readback here can consume the entire label transition.
            if sidebar["sliding"] == true && (sidebar["position"] == 0. || sidebar["position"] == 1.) {
                sidebar = draw(w, cx)?;
            }
            let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let s=json!({"ms":start.elapsed().as_secs_f64()*1000.,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scale":w.scale_factor(),"sidebar":sidebar,"marker":a.elements.get("navigation-marker")});
            Ok::<_,anyhow::Error>((s,w.render_to_image()?))
        })??;
        if name == "reverse"
            && !reversed
            && s["sidebar"]["open"] == false
            && s["sidebar"]["position"]
                .as_f64()
                .is_some_and(|p| p > 0.05 && p < 0.95)
        {
            click(h, "tb-menu", cx)?;
            reversed = true;
        }
        let settled = s["sidebar"]["sliding"] == false
            && s["marker"].as_array().is_none_or(|rows| rows[0] == rows[1]);
        frames.push((s, image));
        if start.elapsed() >= Duration::from_millis(1000) && frames.len() >= 3
            && (settled || start.elapsed() >= Duration::from_millis(1800))
        {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(14))
            .await;
    }
    let mut records = Vec::new();
    for (i, (s, image)) in frames.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        image.save(out.join(&file))?;
        let mut s = s;
        s["file"] = file.into();
        records.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    Ok(records)
}

#[path="route_motion_probe.rs"] mod routed;
#[path="navigation_reorder_probe.rs"] mod reorder;
#[path="workspace_motion_probe.rs"] mod workspaces;
#[path="onboarding_sky_probe.rs"] mod welcome;
#[path="account_motion_probe.rs"] mod accounts;
#[path="mini_equalizer_probe.rs"] mod mini_eq;
#[derive(Clone,Copy,PartialEq)] enum Exercise {Navigation,Library,Routes,Reorder,Workspaces,Welcome,Accounts,MiniEq}
pub fn run_library(out: PathBuf) -> anyhow::Result<()> { run_kind(out, Exercise::Library) }

async fn library_slide(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for page in ["allSongs", "albums", "library"] {
        let id = format!("nav-child-{page}");
        if !cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&id)) {
            click(h, if page == "library" { "nav-group-streaming" } else { "nav-group-local-library" }, cx)?;
            cx.background_executor().timer(Duration::from_millis(400)).await;
        }
        click(h, &id, cx)?;
        cx.background_executor().timer(Duration::from_millis(700)).await;
        let actual = h.update(cx, |v, _, cx| v.shell.read(cx).model.active_page_id.clone())?;
        anyhow::ensure!(actual == page, "expected {page}, got {actual}");
        for phase in ["close", "open"] {
            click(h, "tb-menu", cx)?;
            let start = Instant::now();
            let mut frames = Vec::new();
            let mut middle = None;
            loop {
                let (state, ms, passes) = cx.update_window(h.into(), |_, w, cx| {
                    w.refresh();
                    let pass = w.layout_pass();
                    let before = Instant::now();
                    w.draw(cx).clear(cx);
                    let ms = before.elapsed().as_secs_f64() * 1000.;
                    let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
                    let state: Value = serde_json::from_str(&a.values["sidebar-motion"])?;
                    if middle.is_none() && state["position"].as_f64().is_some_and(|p| p > 0.1 && p < 0.9) {
                        middle = Some(w.render_to_image()?);
                    }
                    Ok::<_, anyhow::Error>((state, ms, w.layout_pass().wrapping_sub(pass)))
                })??;
                let settled = state["open"] == (phase == "open") && state["sliding"] == false;
                frames.push(json!({"sidebar":state, "drawMs":ms, "passes":passes}));
                if settled { break; }
                anyhow::ensure!(start.elapsed() < Duration::from_secs(2), "slide timed out");
                cx.background_executor().timer(Duration::from_millis(4)).await;
            }
            let name = format!("{page}-{phase}");
            fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&frames)?)?;
            middle.ok_or_else(|| anyhow::anyhow!("missing middle frame for {name}"))?
                .save(out.join(format!("{name}.png")))?;
            cx.update_window(h.into(), |_, w, _| w.render_to_image())??
                .save(out.join(format!("{name}-end.png")))?;
        }
    }
    Ok(())
}
pub fn run_mini_eq(out:PathBuf)->anyhow::Result<()> {run_kind(out,Exercise::MiniEq)}
pub fn run_accounts(out:PathBuf)->anyhow::Result<()> {run_kind(out,Exercise::Accounts)}
pub fn run_welcome(out:PathBuf)->anyhow::Result<()> {run_kind(out,Exercise::Welcome)}
pub fn run(out: PathBuf) -> anyhow::Result<()> { run_kind(out,Exercise::Navigation) }
pub fn run_workspaces(out:PathBuf)->anyhow::Result<()> {run_kind(out,Exercise::Workspaces)}
pub fn run_routes(out: PathBuf) -> anyhow::Result<()> { run_kind(out,Exercise::Routes) }
pub fn run_reorder(out:PathBuf)->anyhow::Result<()> {run_kind(out,Exercise::Reorder)}
fn run_kind(out: PathBuf, which:Exercise) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
    }
    let mut config=twilight_core::TwilightRuntimeConfig::isolated(profile.path(),None);
    if which==Exercise::Accounts {let empty=profile.path().join("bundled");fs::create_dir_all(&empty)?;config.bundled_plugins_dir=Some(empty);}
    let rt=TwilightRuntime::new(config)?;
    let _provider_runtime=if which==Exercise::Accounts {Some(accounts::install(&rt,&out)?)}else{None};
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        if matches!(which,Exercise::Welcome|Exercise::Accounts|Exercise::MiniEq) { s.theme=twilight_theme::ThemeMode::Dark; s.blur_effect=true; }
        s.smtc_enabled = false;
        s.motion_preference = twilight_core::MotionPreference::Full;
    })?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        let session = SessionContext::new(Some(rt.clone()), None, Default::default());
        session.publish(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1040.), px(720.)),
                    )));
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                h.update(cx, |v, w, cx| {
                    crate::capture::present_motion_fixture(w,1040.,720.)?;
                    v.shell.update(cx, |s, cx| {
                        s.model.menu_open = true;
                        cx.notify()
                    });
                    Ok::<_, anyhow::Error>(())
                })??;
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;

                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                // Startup placement has settled. Resize the test window without activating it.
                resize(h,1040.,720.,cx).await?;
                cx.background_executor().timer(Duration::from_millis(120)).await;
                if which==Exercise::MiniEq {return mini_eq::exercise(&out,cx).await}
                if which==Exercise::Accounts {return accounts::exercise(h,&out,&rt,cx).await}
                if which==Exercise::Welcome {return welcome::exercise(h,&out,&rt,cx).await}
                if which==Exercise::Workspaces {return workspaces::exercise(h,&out,&rt,cx).await}
                if which==Exercise::Reorder {return reorder::exercise(h,&out,cx).await}
                if which==Exercise::Routes { return routed::exercise(h,&out,&rt,cx).await; }
                if which==Exercise::Library {return library_slide(h,&out,cx).await}
                check_disclosures(h, &out, cx).await?;
                let initial = shoot(h, &out, "initial", cx).await?;
                pointer(h, "nav-item-search", true, cx)?;
                let cancelled = shoot(h, &out, "cancelled", cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, cx| v.shell.read(cx).model.active_page_id.clone())?
                        == "local-home"
                        && cancelled.last().unwrap()["marker"] == initial.last().unwrap()["marker"],
                    "press and drag-off navigated"
                );
                cx.update_window(h.into(), |_, w, cx| {
                    let stroke = gpui::Keystroke::parse("enter")?;
                    w.dispatch_keystroke(stroke.clone(), cx);
                    w.dispatch_event(
                        PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
                        cx,
                    );
                    Ok::<_, anyhow::Error>(())
                })??;
                let keyboard = shoot(h, &out, "keyboard", cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, cx| v.shell.read(cx).model.active_page_id.clone())?
                        == "search"
                        && keyboard
                            .iter()
                            .all(|f| f["marker"].as_array().is_some_and(|p| p[0] == p[1])),
                    "keyboard navigation did not snap"
                );
                click(h, "nav-item-local-home", cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                click(h, "nav-item-search", cx)?;
                let search = shoot(h, &out, "search", cx).await?;
                click(h, "tb-menu", cx)?;
                let close = shoot(h, &out, "close", cx).await?;
                click(h, "tb-menu", cx)?;
                let open = shoot(h, &out, "open", cx).await?;
                let mid = |v: &Value| {
                    v["sidebar"]["position"]
                        .as_f64()
                        .is_some_and(|x| x > 0.02 && x < 0.98)
                };
                anyhow::ensure!(
                    close
                        .iter()
                        .any(|f| mid(f) && f["sidebar"]["snapshot"] == true)
                        && open.iter().any(mid),
                    "missed slide or its inert paint"
                );
                anyhow::ensure!(
                    close.last().unwrap()["sidebar"]["contentPadding"] == 0.
                        && open.last().unwrap()["sidebar"]["position"] == 1.,
                    "sidebar endpoint"
                );
                anyhow::ensure!(
                    search
                        .iter()
                        .any(|f| f["marker"].as_array().is_some_and(|r| r.len() == 2
                            && (r[0][1].as_f64().unwrap() - r[1][1].as_f64().unwrap()).abs()
                                > 0.5)),
                    "no marker in flight"
                );
                anyhow::ensure!(
                    search.last().unwrap()["marker"][0] == search.last().unwrap()["marker"][1],
                    "marker did not settle"
                );
                for (phase,frames,target) in [("open",&open,1.),("close",&close,0.)] {
                    let intermediate=frames.iter().filter(|frame| {
                        let s=&frame["sidebar"];
                        let a=s["labelOpacity"].as_f64().unwrap();
                        a>0.01 && a<0.99 && (s["position"].as_f64().unwrap()-a).abs()>0.01
                    }).count();
                    anyhow::ensure!(intermediate>0 && frames.last().unwrap()["sidebar"]["labelOpacity"]==target,
                        "{phase}: missing independent label fade");
                }
                click(h, "tb-menu", cx)?;
                let reverse = shoot(h, &out, "reverse", cx).await?;
                anyhow::ensure!(
                    reverse
                        .iter()
                        .any(|f| mid(f) && f["sidebar"]["open"] == false)
                        && reverse.last().unwrap()["sidebar"]["position"] == 1.,
                    "interrupted slide did not reopen"
                );
                resize(h,760.,720.,cx).await?;
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                click(h, "tb-menu", cx)?;
                let narrow = shoot(h, &out, "narrow-close", cx).await?;
                anyhow::ensure!(
                    narrow.iter().any(mid)
                        && narrow.iter().all(|f| f["sidebar"]["contentPadding"] == 0.),
                    "narrow sidebar pushed content"
                );
                for (pref, name) in [
                    (twilight_core::MotionPreference::Reduced, "reduced-open"),
                    (twilight_core::MotionPreference::Off, "off-close"),
                ] {
                    rt.app().update_settings(|s| s.motion_preference = pref)?;
                    h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
                    click(h, "tb-menu", cx)?;
                    let frames = shoot(h, &out, name, cx).await?;
                    anyhow::ensure!(
                        frames.iter().all(|f| f["sidebar"]["sliding"] == false && (f["sidebar"]["labelOpacity"]==0. || f["sidebar"]["labelOpacity"]==1.))
                            && frames.last().unwrap()["sidebar"]["open"]
                                == (name == "reduced-open"),
                        "{name} did not snap"
                    );
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
