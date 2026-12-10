//! Real state selectors, conditional canvas hit tests and project readback across all preview pages.
use super::*;
use twilight_theme::{WorkshopLayer, WorkshopLayerKind, WorkshopLayerStateCondition};
use twilight_ui::workspaces::appearance_workspace::WorkshopPreviewState;

async fn captured(h: H, surface: WorkshopSurface, state: WorkshopPreviewState, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let name=format!("appearance-workshop-captured-{}-{}",surface.as_str(),state.as_str());
    for _ in 0..90 {
        frame(h,cx).await?;
        if canvas_probe::rect(h,&name,cx).is_ok_and(|mark| mark[2]==mark[3]) {return Ok(());}
    }
    anyhow::bail!("preview never captured {name}")
}
async fn state_button(h:H, state:WorkshopPreviewState, cx:&mut AsyncApp) -> anyhow::Result<()> {
    event(h,Event::WorkshopTool(Some(WorkshopTool::PreviewOptions)),cx).await?;
    click(h,&format!("appearance-workspace-ws-preview-state-{}",state.as_str()),cx)?;
    frame(h,cx).await?;
    anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.preview_state==state)?,"state button did not update the preview model");
    event(h,Event::WorkshopTool(None),cx).await
}
fn gradient_pixel_fraction(path: &Path, bounds: [f32; 4]) -> anyhow::Result<f32> {
    let image=image::open(path)?.to_rgb8();
    let scale=image.width() as f32/1264.;
    let [x,y,width,height]=bounds;
    let x0=((x+2.)*scale).max(0.) as u32;
    let y0=((y+2.)*scale).max(0.) as u32;
    let x1=((x+width-2.)*scale).max(0.).min(image.width() as f32) as u32;
    let y1=((y+height-2.)*scale).max(0.).min(image.height() as f32) as u32;
    anyhow::ensure!(x1>x0&&y1>y0,"gradient sample has no pixels");
    let mut colored=0usize;
    for y in y0..y1 {for x in x0..x1 {
        let [red,green,blue]=image.get_pixel(x,y).0;
        if red>55&&blue>100&&green<80 {colored+=1;}
    }}
    Ok(colored as f32/((x1-x0)*(y1-y0)) as f32)
}
pub(super) async fn run(h:H,rt:&TwilightRuntime,out:&Path,cx:&mut AsyncApp) -> anyhow::Result<()> {
    let before=serde_json::to_value(rt.app().settings().snapshot())?;
    let mut receipt=json!({"hidden":true,"states":[]});
    event(h,Event::WorkshopTool(Some(WorkshopTool::Layers)),cx).await?;
    event(h,Event::WorkshopCanvasEditing(true),cx).await?;
    let id=project(h,cx)?.id;
    let mut player_layer_bounds=None;
    for surface in [WorkshopSurface::LocalHome,WorkshopSurface::LocalLibrary,WorkshopSurface::StreamingHome,WorkshopSurface::StreamingLibrary,WorkshopSurface::Settings,WorkshopSurface::Player] {
        // The original adds each surface in sequence. Preloading all six would
        // paint a future always-visible player layer into the first five pages.
        let mut snapshot=project(h,cx)?;
        let mut layer=WorkshopLayer::new(format!("scene-{}",surface.as_str().replace('.',"-")),WorkshopLayerKind::Gradient);
        layer.name="状态图层".into();layer.width=65.;layer.height=40.;layer.x=35.;layer.y=31.;
        layer.color_start="#ed177d".into();layer.color_end="#2224cc".into();layer.angle=90.;
        snapshot.layers.get_or_insert_with(Default::default).pure_white.insert(surface,vec![layer]);
        event(h,Event::WorkshopReplaceProject(Box::new(snapshot)),cx).await?;
        event(h,Event::WorkshopTool(Some(WorkshopTool::PreviewOptions)),cx).await?;
        click(h,&format!("appearance-workspace-ws-preview-surface-{}",surface.as_str()),cx)?;
        frame(h,cx).await?;
        anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.active_surface==surface)?,"surface selector did not change scene");
        for state in WorkshopPreviewState::ALL {
            let state=*state;
            let condition=match state { WorkshopPreviewState::Empty=>WorkshopLayerStateCondition::Empty, WorkshopPreviewState::Loading=>WorkshopLayerStateCondition::Loading, WorkshopPreviewState::Done=>WorkshopLayerStateCondition::Done, WorkshopPreviewState::Listening=>WorkshopLayerStateCondition::Listening, _=>WorkshopLayerStateCondition::Always };
            let mut layer=project(h,cx)?.layers.unwrap().pure_white[&surface][0].clone();
            layer.condition=condition;
            event(h,Event::WorkshopUpdateLayer(ThemeTone::PureWhite,surface,layer.clone()),cx).await?;
            event(h,Event::WorkshopSelectLayer(Some(layer.id.clone())),cx).await?;
            state_button(h,state,cx).await?;
            captured(h,surface,state,cx).await?;
            let player_host=canvas_probe::rect(h,"appearance-workshop-player-host-standard",cx)?;
            anyhow::ensure!(player_host.iter().zip([18.,673.859375,1144.,72.140625]).all(|(actual,expected)|(actual-expected).abs()<1.),"paired standard player host differs: {player_host:?}");
            let expected_visible=surface!=WorkshopSurface::Player || matches!(condition,WorkshopLayerStateCondition::Always|WorkshopLayerStateCondition::Listening);
            let selection=canvas_probe::rect(h,"workshop-layer-selection",cx).ok();
            anyhow::ensure!(selection.is_some()==expected_visible,"{surface:?}/{state:?} conditional visibility differs from the original player");
            let name=format!("{}-{}",surface.as_str().replace('.',"-"),state.as_str());
            shot(h,out,&name,cx)?;
            let painted_fraction=if surface==WorkshopSurface::Player {
                if selection.is_some() {player_layer_bounds=selection;}
                let fraction=gradient_pixel_fraction(&out.join(format!("{name}.png")),player_layer_bounds.ok_or_else(||anyhow::anyhow!("player layer bounds missing"))?)?;
                anyhow::ensure!(if expected_visible {fraction>0.25}else{fraction<0.10},"{name}: actual painted gradient differs from conditional visibility ({fraction:.3})");
                Some(fraction)
            } else {None};
            if condition!=WorkshopLayerStateCondition::Always && expected_visible {
                state_button(h,WorkshopPreviewState::Normal,cx).await?;
                captured(h,surface,WorkshopPreviewState::Normal,cx).await?;
                anyhow::ensure!(canvas_probe::rect(h,"workshop-layer-selection",cx).is_err(),"hidden {condition:?} layer retained a hit rectangle");
                state_button(h,state,cx).await?;
                captured(h,surface,state,cx).await?;
            }
            receipt["states"].as_array_mut().unwrap().push(json!({"surface":surface.as_str(),"state":state.as_str(),"layer":layer.id,"condition":condition,"selection":selection,"paintedGradientFraction":painted_fraction,"playerMode":"standard","playerHost":player_host}));
        }
    }
    // A conditional layer can be selected and dragged, and switching to a state
    // where it is hidden cancels the pending gesture instead of committing it.
    event(h,Event::WorkshopSelectSurface(WorkshopSurface::StreamingLibrary),cx).await?;
    let mut layer=project(h,cx)?.layers.unwrap().pure_white[&WorkshopSurface::StreamingLibrary][0].clone();
    layer.condition=WorkshopLayerStateCondition::Empty;
    event(h,Event::WorkshopUpdateLayer(ThemeTone::PureWhite,WorkshopSurface::StreamingLibrary,layer.clone()),cx).await?;
    state_button(h,WorkshopPreviewState::Empty,cx).await?;
    event(h,Event::WorkshopSelectLayer(Some(layer.id.clone())),cx).await?;
    captured(h,WorkshopSurface::StreamingLibrary,WorkshopPreviewState::Empty,cx).await?;
    let r=canvas_probe::rect(h,"workshop-layer-selection",cx)?;
    let p=[r[0]+r[2]*0.7,r[1]+r[3]*0.5];
    event(h,Event::WorkshopSelectLayer(None),cx).await?;
    for kind in ["hover","down"] {canvas_probe::input(h,kind,p,cx)?;}
    frame(h,cx).await?;
    anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.selected_layer_id.as_deref()==Some(layer.id.as_str()))?,"conditional layer could not be selected by pointer");
    canvas_probe::input(h,"move",[p[0]+24.,p[1]+8.],cx)?;frame(h,cx).await?;
    event(h,Event::WorkshopPreviewState(WorkshopPreviewState::Normal),cx).await?;
    canvas_probe::input(h,"up",[p[0]+24.,p[1]+8.],cx)?;frame(h,cx).await?;
    anyhow::ensure!(project(h,cx)?.layers.unwrap().pure_white[&WorkshopSurface::StreamingLibrary][0]==layer,"switching preview state committed the cancelled drag");
    event(h,Event::WorkshopSaveNow,cx).await?;
    let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{id}.json")))?)?;
    let expected=stored.layers.clone();
    event(h,Event::WorkshopDuplicate,cx).await?;
    action(h,AppEvent::AppearancePreset(format!("workshop:{id}")),cx).await?;
    anyhow::ensure!(project(h,cx)?.layers==expected,"reopening the project lost conditional layers");
    anyhow::ensure!(serde_json::to_value(rt.app().settings().snapshot())?==before,"preview selectors changed daily settings");
    receipt["savedRevision"]=json!(stored.revision);
    receipt["stateSwitchCancelledDrag"]=json!(true);
    receipt["conditionalPointerSelection"]=json!(true);
    receipt["savedAndReopened"]=json!(true);
    receipt["dailySettingsUnchanged"]=json!(true);
    fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;
    Ok(())
}
