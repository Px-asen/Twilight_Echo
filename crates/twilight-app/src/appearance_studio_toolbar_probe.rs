//! Paired source toolbar/dock scenarios through real native controls and saved projects.
use super::*;
use twilight_ui::workspaces::appearance_workspace::workshop_context_data as data;
#[path = "appearance_studio_parameter_probe.rs"]
mod parameters;

// Construct child futures outside their callers' poll frames. The default debug
// lowering otherwise reserves a distinct large temporary for every awaited step;
// the first toolbar run measured 707,344 bytes before entering GPUI rendering.
type ProbeFuture<'a, T = ()> =
    std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<T>> + 'a>>;
fn event(h: H, e: Event, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(super::event(h, e, cx))
}
fn frame(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(super::frame(h, cx))
}
fn stable(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(stable_inner(h, cx))
}
fn part(h: H, part: AppearancePartId, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(part_inner(h, part, cx))
}
fn choose<'a>(h: H, id: &'a str, index: usize, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(choose_inner(h, id, index, cx))
}
fn color_target<'a>(h: H, target: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(color_target_inner(h, target, cx))
}
fn rgb<'a>(h: H, hex: &'a str, cx: &'a mut AsyncApp) -> ProbeFuture<'a> {
    Box::pin(rgb_inner(h, hex, cx))
}
fn save<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a, WorkshopProject> {
    Box::pin(save_inner(h, rt, cx))
}
fn snapshot<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    name: &'a str,
    states: &'a mut Vec<serde_json::Value>,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(snapshot_inner(h, rt, out, name, states, cx))
}
fn more(h: H, cx: &mut AsyncApp) -> ProbeFuture<'_> {
    Box::pin(more_inner(h, cx))
}
pub(super) fn run<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(run_inner(h, rt, out, cx))
}
fn layout_suite<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(layout_suite_inner(h, rt, out, states, checks, cx))
}
fn declared_suite<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(declared_suite_inner(h, rt, out, states, checks, cx))
}
fn default_suite<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(default_suite_inner(h, rt, out, states, checks, cx))
}
fn geometry_suite<'a>(
    h: H,
    rt: &'a TwilightRuntime,
    out: &'a Path,
    states: &'a mut Vec<serde_json::Value>,
    checks: &'a mut serde_json::Value,
    cx: &'a mut AsyncApp,
) -> ProbeFuture<'a> {
    Box::pin(geometry_suite_inner(h, rt, out, states, checks, cx))
}

const IMAGE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4AWP4z8Dwn4Hh/38AD/kD/dtv74kAAAAASUVORK5CYII=";
fn asset(id: &str) -> twilight_theme::WorkshopAsset {
    twilight_theme::WorkshopAsset {
        id: id.into(),
        name: if id == "toolbar-imported" {
            "导入的双色图片"
        } else {
            "双色图片"
        }
        .into(),
        r#type: twilight_theme::ThemeAssetType::Image,
        data_url: IMAGE.into(),
        license: "CC0".into(),
        source: "generated two-pixel fixture".into(),
        original_data_url: None,
    }
}
fn declared(mut p: WorkshopProject) -> WorkshopProject {
    p.name = "工具栏绑定验收".into();
    p.editor=Some(serde_json::from_value(json!({"schemaVersion":1,"controls":[
        {"id":"paper","label":"背景颜色","group":"背景","type":"color","variable":"--toolbar-paper","defaults":{"pureWhite":"rgba(237,245,245,0.6)","dark":"rgba(20,40,46,0.7)"}},
        {"id":"image","label":"背景图片","group":"背景","type":"image","variable":"--toolbar-image","defaults":{"pureWhite":"none","dark":"none"}},
        {"id":"card-material","label":"卡片材质","group":"卡片","type":"select","variable":"--toolbar-material","defaults":{"pureWhite":"none","dark":"none"},"options":["none","blur(12px)"]},
        {"id":"card","label":"卡片底色","group":"卡片","type":"color","variable":"--toolbar-card","defaults":{"pureWhite":"#f8fcfa","dark":"#193137"}}
    ]})).unwrap());
    p.base.css.push_str("\nhtml{--toolbar-paper:rgba(237,245,245,0.6);--toolbar-image:none;--toolbar-material:none;--toolbar-card:#f8fcfa}\n.main-content{background-color:var(--toolbar-paper)!important;background-image:var(--toolbar-image)!important;background-size:cover!important}.feature-card{background-color:var(--toolbar-card)!important;backdrop-filter:var(--toolbar-material)!important}");
    p.assets = Some(vec![asset("toolbar-seeded")]);
    p
}
async fn stable_inner(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..80 {
        frame(h, cx).await?;
        let ready = h.update(cx, |_, _, cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .iter()
                .any(|(k, v)| {
                    k.starts_with("appearance-workshop-captured-")
                        && v.first().is_some_and(|r| r[2] == r[3])
                })
        })?;
        if ready {
            for _ in 0..5 {
                frame(h, cx).await?;
            }
            return Ok(());
        }
    }
    anyhow::bail!("workshop preview capture did not settle")
}
async fn part_inner(h: H, part: AppearancePartId, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let id = format!("appearance-dock-part-{}", part.meta().key);
    let mut hit = None;
    for _ in 0..16 {
        let r = canvas_probe::rect(h, &id, cx)?;
        let port = canvas_probe::rect(h, "appearance-workshop-dock-scrollport", cx)?;
        let left = r[0].max(port[0]);
        let right = (r[0] + r[2]).min(port[0] + port[2]);
        if right - left >= 12. {
            hit = Some([(left + right) * 0.5, r[1] + r[3] * 0.5]);
            break;
        }
        let delta = if r[0] < port[0] { 100. } else { -100. };
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(port[0] + port[2] * 0.5), px(port[1] + port[3] * 0.5)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    let hit = hit.ok_or_else(|| anyhow::anyhow!("dock part {part:?} could not be scrolled into view"))?;
    canvas_probe::input(h, "hover", hit, cx)?;
    canvas_probe::input(h, "down", hit, cx)?;
    canvas_probe::input(h, "up", hit, cx)?;
    stable(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |app, _, _| app
            .shared
            .lock()
            .unwrap()
            .appearance_workspace
            .active_part
            == part)?,
        "dock failed to select {part:?}"
    );
    Ok(())
}
async fn choose_inner(h: H, id: &str, index: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    frame(h, cx).await?;
    click(h, &format!("{id}-opt-{index}"), cx)?;
    stable(h, cx).await
}
async fn color_target_inner(h: H, target: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let index = h
        .update(cx, |a, _, _| {
            let g = a.shared.lock().unwrap();
            let m = &g.appearance_workspace;
            data::color_options(&m.workshop.project, m.active_part, m.tone, "local")
                .iter()
                .position(|entry| entry.id == target)
        })?
        .ok_or_else(|| anyhow::anyhow!("missing color target {target}"))?;
    choose(h, "appearance-workshop-color-target", index, cx).await
}
async fn rgb_inner(h: H, hex: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (id, tone, key, value) = h.update(cx, |a, _, _| {
        let g = a.shared.lock().unwrap();
        let m = &g.appearance_workspace;
        let options = data::color_options(&m.workshop.project, m.active_part, m.tone, "local");
        let key = data::selected_color(&options, &m.workshop_context_color);
        let value = options.iter().find(|o| o.id == key).unwrap().value.clone();
        (m.workshop.project.id.clone(), m.tone, key, value)
    })?;
    event(
        h,
        Event::WorkshopColorPicked(id, tone, key, value, Ok(Some(hex.into()))),
        cx,
    )
    .await?;
    stable(h, cx).await
}
async fn save_inner(
    h: H,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<WorkshopProject> {
    let generation = h.update(cx, |app, _, _| app.appearance_domain.workshop_save_generation)?;
    event(h, Event::WorkshopSaveDraft(generation), cx).await?;
    let p = project(h, cx)?;
    Ok(serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{}.json", p.id)),
    )?)?)
}
async fn snapshot_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    name: &str,
    states: &mut Vec<serde_json::Value>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    stable(h, cx).await?;
    let stored = save(h, rt, cx).await?;
    shot(h, out, name, cx)?;
    let observation=h.update(cx,|a,w,cx|{let g=a.shared.lock().unwrap();let m=&g.appearance_workspace;let options=data::color_options(&m.workshop.project,m.active_part,m.tone,"local");
        json!({"name":name,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"part":m.active_part,"toolbarVisible":m.workshop_context_visible,"partFocus":m.workshop_part_focus,"colorTarget":data::selected_color(&options,&m.workshop_context_color),"colorOptions":options.iter().map(|o|json!({"id":o.id,"label":o.label,"value":o.value})).collect::<Vec<_>>(),"tool":format!("{:?}",m.workshop_tool),"trial":m.workshop_live_preview,"notice":m.workshop_notice,"revision":stored.revision,"marks":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(k,_)|k.starts_with("appearance-")).collect::<std::collections::BTreeMap<_,_>>()})
    })?;
    fs::write(
        out.join(format!("{name}-project.json")),
        serde_json::to_vec_pretty(&stored)?,
    )?;
    states.push(observation);
    Ok(())
}
async fn more_inner(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, "appearance-workshop-context-more", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |a, _, _| a
            .shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop_tool
            == Some(WorkshopTool::Context))?,
        "More did not open current group"
    );
    let r = canvas_probe::rect(h, "appearance-workshop-context-search", cx)?;
    anyhow::ensure!(r[2] > 100. && r[3] >= 20., "More search is collapsed: {r:?}");
    click(h, "appearance-workshop-context-search", cx)?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut stroke = gpui::Keystroke::parse("x")?;
        stroke.key_char = Some("导航".into());
        w.dispatch_keystroke(stroke, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |_, _, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("workshop-context-search").is_some_and(|value|value == "导航")
    })?, "More search did not accept typed text");
    key(h, "ctrl-a", cx)?;
    key(h, "backspace", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |_, _, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("workshop-context-search").is_some_and(String::is_empty)
    })?, "More search did not clear");
    Ok(())
}
async fn run_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let daily = serde_json::to_value(rt.app().settings().snapshot())?;
    let mode = std::env::var("TWILIGHT_GPUI_STUDIO_TOOLBAR").unwrap_or_default();
    let mut states = Vec::new();
    let mut checks = json!({});
    event(h, Event::WorkshopTool(Some(WorkshopTool::Project)), cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    if mode == "declared" {
        event(
            h,
            Event::WorkshopReplaceProject(Box::new(declared(project(h, cx)?))),
            cx,
        )
        .await?;
    }
    stable(h, cx).await?;
    match mode.as_str() {
        "palette-base" => parameters::run_palette_base(h, rt, out, &mut states, &mut checks, cx).await?,
        "group-return" => parameters::run_group_return(h, rt, out, &mut states, &mut checks, cx).await?,
        "parameters" => parameters::run(h, rt, out, &mut states, &mut checks, cx).await?,
        "parameters-extra" => parameters::run_extras(h, rt, out, &mut states, &mut checks, cx).await?,
        "parameters-tail" => parameters::run_tail(h, rt, out, &mut states, &mut checks, cx).await?,
        "geometry" => geometry_suite(h, rt, out, &mut states, &mut checks, cx).await?,
        "layout" => layout_suite(h, rt, out, &mut states, &mut checks, cx).await?,
        "declared" => declared_suite(h, rt, out, &mut states, &mut checks, cx).await?,
        _ => default_suite(h, rt, out, &mut states, &mut checks, cx).await?,
    }
    anyhow::ensure!(
        serde_json::to_value(rt.app().settings().snapshot())? == daily,
        "toolbar changed daily settings"
    );
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"mode":mode,"hidden":true,"states":states,"checks":checks,"settingsUnchanged":true,"colorDialog":"native chooser completion boundary supplies RGB; alpha/persistence use production handlers","importDialog":"generated PNG at file-return boundary; binding/persistence use production handler","apply":"button state captured; installation separate"}),
        )?,
    )?;
    Ok(())
}

async fn geometry_suite_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    states: &mut Vec<serde_json::Value>,
    checks: &mut serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut metrics = json!({});
    for part_id in [AppearancePartId::Overview, AppearancePartId::Controls, AppearancePartId::Navigation, AppearancePartId::Card, AppearancePartId::InnerPanel] {
        part(h, part_id, cx).await?;
        snapshot(h, rt, out, &format!("part-{}", part_id.meta().key), states, cx).await?;
        if part_id != AppearancePartId::InnerPanel {
            let raw = h.update(cx, |_, _, cx| cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("appearance-local-home-metrics").cloned())?
                .ok_or_else(|| anyhow::anyhow!("missing actual home geometry"))?;
            let measured: [f32; 4] = serde_json::from_str(&raw)?;
            let open = matches!(part_id,AppearancePartId::Navigation|AppearancePartId::Card);
            anyhow::ensure!((measured[0] - if open {948.}else{1172.}).abs()<0.1,"incorrect page width for {part_id:?}: {measured:?}");
            if open {
                anyhow::ensure!((measured[2]-27.449).abs()<0.2 && (measured[3]-168.).abs()<0.1,"hero sizes do not follow actual content: {measured:?}");
            }
            metrics[part_id.meta().key]=json!({"pageWidth":measured[0],"cardInnerWidth":measured[1],"titleSize":measured[2],"sleeveSize":measured[3]});
        }
    }
    checks["localHomeGeometry"] = metrics;
    Ok(())
}

async fn layout_suite_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    states: &mut Vec<serde_json::Value>,
    checks: &mut serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    snapshot(h, rt, out, "initial-overview", states, cx).await?;
    part(h, AppearancePartId::InnerPanel, cx).await?;
    for width in [1000, 900] {
        let hwnd = h.update(cx, |_, w, _| {
            crate::capture::extract_window_hwnd(w).unwrap().0 as usize
        })?;
        cx.background_executor()
            .spawn(async move {
                super::super::super::settings_navigation_probe::size_hidden(hwnd, width, 727)
            })
            .await?;
        snapshot(h, rt, out, &format!("width-{width}"), states, cx).await?;
        more(h, cx).await?;
        snapshot(h, rt, out, &format!("more-width-{width}"), states, cx).await?;
        let p = canvas_probe::rect(h, "appearance-workshop-inspector", cx)?;
        anyhow::ensure!(
            p[0] >= 0. && p[0] + p[2] <= width as f32 + 1.,
            "popup escaped narrow window: {p:?}"
        );
        click(h, "appearance-workspace-ws-close", cx)?;
        frame(h, cx).await?;
    }
    checks["responsivePopupBounds"] = json!(true);
    // At 900px the last part starts outside the clipped port. Exercise both
    // scroll directions through ordinary input after the paired screenshots.
    part(h, AppearancePartId::AppearanceTheme, cx).await?;
    part(h, AppearancePartId::InnerPanel, cx).await?;
    checks["narrowDockScrollAndSelection"] = json!(true);

    Ok(())
}

async fn declared_suite_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    states: &mut Vec<serde_json::Value>,
    checks: &mut serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    part(h, AppearancePartId::InnerPanel, cx).await?;
    color_target(h, "control:paper", cx).await?;
    snapshot(h, rt, out, "declared-background", states, cx).await?;
    rgb(h, "#345678", cx).await?;
    anyhow::ensure!(
        project(h, cx)?.values.pure_white["paper"].replace(' ', "") == "rgba(52,86,120,0.6)"
    );
    snapshot(h, rt, out, "declared-color", states, cx).await?;
    checks["sourceControlAndOpacity"] = json!(true);
    choose(h, "appearance-workshop-direct-image", 1, cx).await?;
    anyhow::ensure!(project(h, cx)?.values.pure_white["image"].contains(IMAGE));
    snapshot(h, rt, out, "image-selected", states, cx).await?;
    choose(h, "appearance-workshop-direct-image", 0, cx).await?;
    anyhow::ensure!(project(h, cx)?.values.pure_white["image"] == "none");
    snapshot(h, rt, out, "image-cleared", states, cx).await?;
    let id = project(h, cx)?.id;
    event(
        h,
        Event::WorkshopBoundAssetPicked(
            id,
            ThemeTone::PureWhite,
            "image".into(),
            Ok(asset("toolbar-imported")),
        ),
        cx,
    )
    .await?;
    anyhow::ensure!(project(h, cx)?.values.pure_white["image"].contains(IMAGE));
    snapshot(h, rt, out, "image-imported-and-bound", states, cx).await?;
    checks["importBinding"] = json!(true);
    part(h, AppearancePartId::Card, cx).await?;
    snapshot(h, rt, out, "declared-material", states, cx).await?;
    choose(h, "appearance-workshop-direct-material", 1, cx).await?;
    anyhow::ensure!(project(h, cx)?.values.pure_white["card-material"] == "blur(12px)");
    snapshot(h, rt, out, "material-blur", states, cx).await?;
    choose(h, "appearance-workshop-direct-material", 0, cx).await?;
    snapshot(h, rt, out, "material-none", states, cx).await?;
    more(h, cx).await?;
    snapshot(h, rt, out, "declared-more-open", states, cx).await?;
    click(h, "appearance-workspace-ws-close", cx)?;
    frame(h, cx).await?;
    click(h, "appearance-save-project", cx)?;
    snapshot(h, rt, out, "declared-dock-save", states, cx).await?;
    click(h, "appearance-workshop-trial", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(window_state(h, cx)?.2);
    snapshot(h, rt, out, "dock-trial", states, cx).await?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(!window_state(h, cx)?.2);
    snapshot(h, rt, out, "dock-trial-restored", states, cx).await?;
    checks["trialRestored"] = json!(true);

    // Opaque card paint masks backdrop blur; this independent pair exposes the
    // rendered effect against the same high-contrast image as the source fixture.
    part(h, AppearancePartId::InnerPanel, cx).await?;
    let checker: twilight_theme::WorkshopAsset = serde_json::from_str(include_str!("../../../scripts/fixtures/gpui-workshop-blur-checker.json"))?;
    let id = project(h, cx)?.id;
    event(h, Event::WorkshopBoundAssetPicked(id, ThemeTone::PureWhite, "image".into(), Ok(checker)), cx).await?;
    event(h, Event::WorkshopSetCss(".feature-card{background-color:rgba(248,252,250,.45)!important}".into()), cx).await?;
    part(h, AppearancePartId::Card, cx).await?;
    choose(h, "appearance-workshop-direct-material", 0, cx).await?;
    snapshot(h, rt, out, "visible-material-none", states, cx).await?;
    choose(h, "appearance-workshop-direct-material", 1, cx).await?;
    snapshot(h, rt, out, "visible-material-blur", states, cx).await?;
    checks["visibleMaterialFixture"] = json!(true);

    Ok(())
}

async fn default_suite_inner(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    states: &mut Vec<serde_json::Value>,
    checks: &mut serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for part_id in [
        AppearancePartId::Overview,
        AppearancePartId::InnerPanel,
        AppearancePartId::OuterPanel,
        AppearancePartId::Controls,
        AppearancePartId::Navigation,
        AppearancePartId::Material,
        AppearancePartId::PlayerBar,
        AppearancePartId::PlayerPage,
        AppearancePartId::Card,
        AppearancePartId::GlobalFont,
        AppearancePartId::AppearanceTheme,
    ] {
        part(h, part_id, cx).await?;
        snapshot(
            h,
            rt,
            out,
            &format!("part-{}", part_id.meta().key),
            states,
            cx,
        )
        .await?;
    }
    part(h, AppearancePartId::Navigation, cx).await?;
    color_target(h, "token:navigation.surface", cx).await?;
    snapshot(h, rt, out, "color-target", states, cx).await?;
    rgb(h, "#234567", cx).await?;
    anyhow::ensure!(
        project(h, cx)?.tokens.pure_white["navigation.surface"].replace(' ', "")
            == "rgba(35,69,103,0.94)"
    );
    snapshot(h, rt, out, "color-changed", states, cx).await?;
    checks["opacityPreserved"] = json!(true);
    click(h, "appearance-undo", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !project(h, cx)?
            .tokens
            .pure_white
            .contains_key("navigation.surface")
    );
    snapshot(h, rt, out, "dock-undo", states, cx).await?;
    click(h, "appearance-redo", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        project(h, cx)?
            .tokens
            .pure_white
            .contains_key("navigation.surface")
    );
    snapshot(h, rt, out, "dock-redo", states, cx).await?;
    click(h, "appearance-reset-cat", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !project(h, cx)?
            .tokens
            .pure_white
            .contains_key("navigation.surface")
    );
    snapshot(h, rt, out, "dock-reset", states, cx).await?;
    checks["undoRedoReset"] = json!(true);
    more(h, cx).await?;
    snapshot(h, rt, out, "more-open", states, cx).await?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop_tool
            .is_none()
    })?);
    snapshot(h, rt, out, "more-escape", states, cx).await?;
    anyhow::ensure!(
        canvas_probe::rect(h, "appearance-workshop-more-focused", cx).is_ok(),
        "Escape failed to restore More focus"
    );
    checks["escapeRestoresFocus"] = json!(true);
    more(h, cx).await?;
    click(h, "appearance-workspace-ws-close", cx)?;
    snapshot(h, rt, out, "more-close-button", states, cx).await?;
    click(h, "appearance-save-project", cx)?;
    snapshot(h, rt, out, "dock-save", states, cx).await?;

    Ok(())
}
