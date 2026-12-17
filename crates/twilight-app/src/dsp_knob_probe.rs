//! Parameter EQ controls through the actual workspace and isolated Bridge engine.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{path::Path, time::Instant};
type H = WindowHandle<TwilightDesktopApp>;
#[path = "eq_spectrum_probe.rs"]
mod eq_spectrum_probe;
fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        a.elements.clear();
        a.values.clear();
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn state(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c,|a,_,cx|{let s=a.shared.lock().unwrap();let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();json!({"bands":s.dsp_workspace.eq_bands,"saved":a.runtime.as_ref().unwrap().app().settings().snapshot().audio_processing.eq_bands,"undo":a.dsp_domain.undo_stack.len(),"menu":s.dsp_workspace.open_dropdown,"error":s.dsp_workspace.status_message,"values":audit.values.iter().filter(|(k,_)|k.contains("knob")).collect::<std::collections::BTreeMap<_,_>>()})}).map_err(Into::into)
}
async fn settle(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        draw(h, c)?;
        c.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    Ok(())
}
pub(super) fn center(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<Point<Pixels>> {
    h.update(c, |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|x| x.first())
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(
            p.y > px(40.) && p.y < w.viewport_size().height - px(40.),
            "{id} outside viewport {b:?}"
        );
        Ok(p)
    })?
}
pub(super) fn pointer(
    h: H,
    p: Point<Pixels>,
    action: &str,
    shift: bool,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let modifiers = Modifiers {
            shift,
            ..Default::default()
        };
        match action {
            "down" => w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    modifiers,
                    ..Default::default()
                }),
                cx,
            ),
            "up" => w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    modifiers,
                    ..Default::default()
                }),
                cx,
            ),
            _ => w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    pressed_button: Some(MouseButton::Left),
                    modifiers,
                    ..Default::default()
                }),
                cx,
            ),
        };
    })?;
    Ok(())
}
fn click(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    let p = center(h, id, c)?;
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        )
    })?;
    pointer(h, p, "down", false, c)?;
    pointer(h, p, "up", false, c)
}
fn key(h: H, key: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let k = Keystroke::parse(key)?;
        w.dispatch_keystroke(k.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn input(h: H, field: &str, value: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    let id = format!("dsp-workspace-knob-{field}-0-value");
    c.update_window(h.into(), |_, w, cx| {
        let e = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs
            .get(&id)
            .and_then(|e| e.upgrade())
            .ok_or_else(|| anyhow::anyhow!("input absent {id}"))?;
        e.update(cx, |e, cx| {
            let n = e.text_length_utf16(w, cx).unwrap();
            e.focus_native_range(0..n, w, cx);
            e.replace_text_in_range(Some(0..n), value, w, cx);
        });
        Ok::<_, anyhow::Error>(())
    })??;
    key(h, "enter", c)?;
    settle(h, c).await
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn parameter_editor(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<Value> {
    use twilight_ui::workspaces::dsp_workspace::{DspEqOp, EqBandModel, EqFilterType};
    let seed = |h: H, c: &mut AsyncApp, bands: Vec<EqBandModel>| -> anyhow::Result<()> {
        h.update(c, |a, _, cx| {
            a.handle_dsp_domain_event(
                super::dsp_workspace_controller::Event::EqOp(DspEqOp::ApplySnapshot(0., bands)),
                cx,
            )
        })?;
        Ok(())
    };
    let select = |h: H,
                  i: usize,
                  modifiers: Modifiers,
                  clicks: usize,
                  c: &mut AsyncApp|
     -> anyhow::Result<()> {
        let pos = center(h, &format!("dsp-workspace-peq-node-{i}"), c)?;
        mouse(h, pos, "down", modifiers, clicks, c)?;
        mouse(h, pos, "up", modifiers, clicks, c)
    };
    let selection = |h: H, c: &mut AsyncApp| -> anyhow::Result<Value> {
        c.update_window(h.into(), |_, _, cx| serde_json::from_str::<Value>(&cx.global::<twilight_ui::audit::NativeUiAudit>().values["dsp-workspace-peq-selection"]).map_err(Into::into))?
    };
    let initial = vec![
        EqBandModel::peak(1000., 6., 1.),
        EqBandModel::peak(100., 3., 2.),
        EqBandModel::peak(5000., -3., 0.5),
        EqBandModel {
            filter_type: EqFilterType::Notch,
            ..EqBandModel::peak(2000., 9., 1.)
        },
    ];
    h.update(c, |a, _, cx| {
        a.apply_theme_and_menu(
            twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
            twilight_theme::ThemeMode::Light,
            false,
            cx,
        );
        a.sync_shell_chrome(cx);
    })?;
    seed(h, c, initial.clone())?;
    settle(h, c).await?;
    select(
        h,
        2,
        Modifiers {
            control: true,
            ..Default::default()
        },
        1,
        c,
    )?;
    settle(h, c).await?;
    anyhow::ensure!(
        selection(h, c)?["selected"] == json!([0, 2]),
        "Ctrl selection: {}",
        selection(h, c)?
    );
    let before = state(h, c)?;
    let p = center(h, "dsp-workspace-peq-node-0", c)?;
    let bounds = c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>().elements["dsp-workspace-peq-surface"][0]
    });
    let target = p + point(
        px(bounds[2] * (2_f32.ln() / 1000_f32.ln())),
        px(-bounds[3] * 0.25),
    );
    mouse(h, p, "down", Modifiers::default(), 1, c)?;
    draw(h, c)?;
    mouse(h, target, "move", Modifiers::default(), 1, c)?;
    draw(h, c)?;
    let during = state(h, c)?;
    let preview = selection(h, c)?;
    anyhow::ensure!(
        during["saved"] == before["saved"] && during["undo"] == before["undo"],
        "curve committed during gesture"
    );
    anyhow::ensure!(
        (preview["preview"][0]["frequency"].as_f64().unwrap() - 2000.).abs() < 0.1,
        "curve preview: {preview}"
    );
    shot(h, c, out, "curve-group-preview")?;
    mouse(h, target, "up", Modifiers::default(), 1, c)?;
    settle(h, c).await?;
    let committed = state(h, c)?;
    anyhow::ensure!(committed["undo"].as_u64() == before["undo"].as_u64().map(|n| n + 1));
    anyhow::ensure!(
        (committed["saved"][0]["gain"].as_f64().unwrap() - 12.).abs() < 0.01
            && (committed["saved"][2]["gain"].as_f64().unwrap() + 6.).abs() < 0.01
    );
    seed(h, c, initial.clone())?;
    settle(h, c).await?;
    select(h, 1, Modifiers::default(), 1, c)?;
    settle(h, c).await?;
    select(
        h,
        3,
        Modifiers {
            shift: true,
            ..Default::default()
        },
        1,
        c,
    )?;
    settle(h, c).await?;
    anyhow::ensure!(
        selection(h, c)?["selected"] == json!([1, 0, 3]),
        "frequency-ordered range: {}",
        selection(h, c)?
    );
    key(h, "escape", c)?;
    settle(h, c).await?;
    let b = c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>().elements["dsp-workspace-peq-surface"][0]
    });
    let a = point(px(b[0] + 2.), px(b[1] + 2.));
    let z = point(px(b[0] + b[2] - 2.), px(b[1] + b[3] * 0.4));
    mouse(h, a, "down", Modifiers::default(), 1, c)?;
    draw(h, c)?;
    mouse(h, z, "move", Modifiers::default(), 1, c)?;
    draw(h, c)?;
    anyhow::ensure!(
        selection(h, c)?["selected"] == json!([0, 1]),
        "box selection: {}",
        selection(h, c)?
    );
    shot(h, c, out, "curve-box-selection")?;
    mouse(h, z, "up", Modifiers::default(), 1, c)?;
    settle(h, c).await?;
    let reset_before = state(h, c)?;
    select(h, 0, Modifiers::default(), 2, c)?;
    settle(h, c).await?;
    let reset = state(h, c)?;
    anyhow::ensure!(
        reset["saved"][0]["gain"] == 0.
            && reset["saved"][1]["gain"] == 0.
            && reset["undo"].as_u64() == reset_before["undo"].as_u64().map(|n| n + 1)
    );
    let b = c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>().elements["dsp-workspace-peq-surface"][0]
    });
    let bg = point(px(b[0] + b[2] * 0.8), px(b[1] + b[3] * 0.8));
    mouse(h, bg, "down", Modifiers::default(), 1, c)?;
    mouse(h, bg, "up", Modifiers::default(), 1, c)?;
    settle(h, c).await?;
    mouse(h, bg, "down", Modifiers::default(), 2, c)?;
    mouse(h, bg, "up", Modifiers::default(), 2, c)?;
    settle(h, c).await?;
    anyhow::ensure!(
        state(h, c)?["saved"].as_array().unwrap().len() == 5,
        "double click did not add one band"
    );
    key(h, "ctrl-a", c)?;
    key(h, "delete", c)?;
    settle(h, c).await?;
    anyhow::ensure!(
        state(h, c)?["saved"].as_array().unwrap().is_empty(),
        "delete selection did not clear all bands"
    );
    seed(
        h,
        c,
        (0..32)
            .map(|i| EqBandModel::peak(20. * 1000_f64.powf(i as f64 / 31.), 0., 1.))
            .collect(),
    )?;
    settle(h, c).await?;
    for _ in 0..18 {
        draw(h, c)?;
        let visible = c.update_window(h.into(), |_, _, cx| {
            let elements = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let b = elements["dsp-workspace-peq-row-q-31"][0];
            let viewport = elements["dsp-workspace-peq-table-scroll"][0];
            b[1] >= viewport[1] && b[1] + b[3] <= viewport[1] + viewport[3]
        })?;
        if visible {
            break;
        }
        let table_center = center(h, "dsp-workspace-peq-table-scroll", c)?;
        c.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: table_center,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-220.))),
                    ..Default::default()
                }),
                cx,
            )
        })?;
        settle(h, c).await?;
    }
    let last = center(h, "dsp-workspace-peq-row-q-31", c)?;
    anyhow::ensure!(last.y > px(70.));
    for (field, value, expected) in [
        ("q", "19.87", 19.87),
        ("f", "95000.25", 95000.25),
        ("g", "-23.15", -23.15),
    ] {
        edit_input(h, &format!("dsp-workspace-peq-row-{field}-31"), value, c).await?;
        let name = match field {
            "f" => "frequency",
            "g" => "gain",
            _ => "q",
        };
        anyhow::ensure!(
            state(h, c)?["saved"][31][name] == expected,
            "table decimal {field}"
        );
    }
    click(h, "dsp-workspace-peq-row-filter-31-trigger", c)?;
    settle(h, c).await?;
    key(h, "end", c)?;
    key(h, "enter", c)?;
    settle(h, c).await?;
    anyhow::ensure!(
        state(h, c)?["saved"][31]["filterType"] == "notch",
        "filter dropdown did not choose notch: {}",
        state(h, c)?
    );
    shot(h, c, out, "table-band-32")?;
    let tail = state(h, c)?;
    Ok(
        json!({"passed":true,"during":during,"preview":preview,"after":committed,"reset":reset,"tail":tail}),
    )
}
fn mouse(
    h: H,
    pos: Point<Pixels>,
    action: &str,
    modifiers: Modifiers,
    clicks: usize,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let event = match action {
            "down" => PlatformInput::MouseDown(MouseDownEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: clicks,
                modifiers,
                ..Default::default()
            }),
            "up" => PlatformInput::MouseUp(MouseUpEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: clicks,
                modifiers,
                ..Default::default()
            }),
            _ => PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                pressed_button: Some(MouseButton::Left),
                modifiers,
                ..Default::default()
            }),
        };
        w.dispatch_event(event, cx);
    })?;
    Ok(())
}
async fn edit_input(h: H, id: &str, value: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let e = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs
            .get(id)
            .and_then(|e| e.upgrade())
            .ok_or_else(|| anyhow::anyhow!("input missing {id}"))?;
        e.update(cx, |e, cx| {
            let n = e.text_length_utf16(w, cx).unwrap();
            e.focus_native_range(0..n, w, cx);
            e.replace_text_in_range(Some(0..n), value, w, cx);
        });
        Ok::<_, anyhow::Error>(())
    })??;
    key(h, "enter", c)?;
    settle(h, c).await
}
fn saved(s: &Value, field: &str) -> f64 {
    s["saved"][0][field].as_f64().unwrap()
}
async fn drag(h: H, amount: f32, shift: bool, c: &mut AsyncApp) -> anyhow::Result<(Value, Value)> {
    let p = center(h, "dsp-workspace-knob-gain-0-face", c)?;
    pointer(h, p, "down", shift, c)?;
    draw(h, c)?;
    pointer(h, p - point(px(0.), px(amount)), "move", shift, c)?;
    draw(h, c)?;
    let during = state(h, c)?;
    pointer(h, p - point(px(0.), px(amount)), "up", shift, c)?;
    settle(h, c).await?;
    Ok((during, state(h, c)?))
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    if std::env::var_os("TWILIGHT_GPUI_EQ_SPECTRUM").is_some() {
        eq_spectrum_probe::start(h, rt, out, done, cx);
        return;
    }
    cx.spawn(async move|c|{
let result=async{
    if let Ok(path) = std::env::var("TWILIGHT_GPUI_METER_WAV") {
        rt.app().update_settings(|s| {
            s.audio_device = "48000/2".into();
            s.audio_processing.direct_mode = false;
            s.audio_processing.dsp_enabled = true;
            s.audio_processing.fft_enabled = true;
            s.software_volume = 1.;
        })?;
        let engine = Arc::new(twilight_core::tae::Engine::new()?);
        rt.app().attach_native_engine(engine.clone())?;
        rt.app().playback().apply_output_config(twilight_core::tae::OutputConfig {
            output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(), ..Default::default()
        })?;
        h.update(c, |a, w, cx| {
            a.reload_rack(cx);
            a.set_active_tool(Some(TitleBarTool::Dsp), cx);
            a.shared.lock().unwrap().dsp_workspace.active_tab = twilight_ui::workspaces::AudioWorkspaceTab::Overview;
            crate::capture::present_motion_fixture(w, 1440., 1040.)
        })??;
        crate::app_controller::navigation_motion_probe::resize(h, 1440., 1040., c).await?;
        settle(h, c).await?;
        engine.set_volume(1.)?;
        engine.play(&path, 0.)?;
        rt.app().playback().tick(now_epoch_ms())?;
        for _ in 0..24 {
            for _ in 0..5 { engine.pull_bridge_pcm_timeline(2048, 2, 16384)?; }
            draw(h,c)?;
            c.background_executor().timer(Duration::from_millis(60)).await;
        }
        settle(h, c).await?;
        shot(h, c, &out, "overview")?;
        let ov = h.update(c, |a, _, _| a.shared.lock().unwrap().dsp_workspace.overview.clone())?;
        fs::write(out.join("meter.json"), serde_json::to_vec_pretty(&ov)?)?;
        anyhow::ensure!(ov.lufs_short_term.is_some() && ov.lufs_integrated.is_some() && ov.true_peak_db.is_some(), "no live overview: {:?}", engine.dsp_graph_status()?);
        engine.stop()?;
        rt.app().playback().tick(now_epoch_ms())?;
        settle(h, c).await?;
        shot(h, c, &out, "stopped")?;
        anyhow::ensure!(h.update(c, |a, _, _| a.shared.lock().unwrap().dsp_workspace.overview.lufs_integrated.is_none())?);
        return Ok(());
    }
    rt.app().update_settings(|s|{s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();s.audio_processing.eq_mode="parametric".into();s.audio_processing.eq_enabled=true;s.audio_processing.dsp_enabled=false;s.audio_processing.eq_bands=vec![serde_json::from_value(json!({"frequency":1000.,"gain":0.,"q":1.,"enabled":true,"filterType":"peak"})).unwrap(),serde_json::from_value(json!({"frequency":2000.,"gain":0.,"q":1.,"enabled":true,"filterType":"peak"})).unwrap()];})?;
    rt.app().attach_native_engine(Arc::new(twilight_core::tae::Engine::new()?))?;
    rt.app().playback().edit_output_parameter(rt.app().settings(),twilight_core::playback::OutputChange::BufferFrames(0))?;
    anyhow::ensure!(rt.app().playback().native().unwrap().engine.playback_info()?.output_info.actual_backend=="bridge-pcm");
    h.update(c,|a,w,cx|{a.reload_rack(cx);a.set_active_tool(Some(TitleBarTool::Dsp),cx);{let mut s=a.shared.lock().unwrap();s.dsp_workspace.active_tab=twilight_ui::workspaces::AudioWorkspaceTab::Equalizer;s.dsp_workspace.eq_mode=twilight_ui::workspaces::EqMode::Parametric;s.dsp_workspace.selected_band_idx=0;}crate::capture::present_motion_fixture(w,1264.,1050.)})??;
    crate::app_controller::navigation_motion_probe::resize(h,1264.,1050.,c).await?;settle(h,c).await?;shot(h,c,&out,"light")?;
    let preset="dsp-workspace-peq-preset";click(h,preset,c)?;settle(h,c).await?;anyhow::ensure!(state(h,c)?["menu"]=="peq-preset");key(h,"enter",c)?;settle(h,c).await?;anyhow::ensure!(state(h,c)?["menu"].is_null());key(h,"space",c)?;settle(h,c).await?;anyhow::ensure!(state(h,c)?["menu"]=="peq-preset");key(h,"enter",c)?;settle(h,c).await?;
    click(h,"dsp-workspace-knob-freq-0-face",c)?;key(h,"up",c)?;settle(h,c).await?;anyhow::ensure!(saved(&state(h,c)?,"frequency")==1025.);
    key(h,"shift-up",c)?;settle(h,c).await?;anyhow::ensure!(saved(&state(h,c)?,"frequency")==1030.);
    key(h,"home",c)?;settle(h,c).await?;anyhow::ensure!(saved(&state(h,c)?,"frequency")==10.);
    key(h,"end",c)?;settle(h,c).await?;anyhow::ensure!(saved(&state(h,c)?,"frequency")==96000.);input(h,"freq","1000",c).await?;
    let before=state(h,c)?;let(during,after)=drag(h,36.,false,c).await?;anyhow::ensure!(saved(&during,"gain")==0.&&during["undo"]==before["undo"],"drag committed before release");anyhow::ensure!(during["values"]["dsp-workspace-knob-gain-0-value"]=="9.6","preview not visible: {during}");anyhow::ensure!(saved(&after,"gain")==9.6&&after["undo"].as_u64()==before["undo"].as_u64().map(|n|n+1),"drag did not commit once: {after}");
    input(h,"gain","0",c).await?;let(_,fine)=drag(h,18.,true,c).await?;anyhow::ensure!(saved(&fine,"gain")==0.5);
    input(h,"gain","0",c).await?;let wheel_before=state(h,c)?;let pos=center(h,"dsp-workspace-knob-gain-0-face",c)?;
    for _ in 0..2{c.update_window(h.into(),|_,w,cx|w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:pos,delta:ScrollDelta::Pixels(point(px(0.),px(40.))),..Default::default()}),cx))?;draw(h,c)?;}
    let wheel_preview=state(h,c)?;anyhow::ensure!(saved(&wheel_preview,"gain")==0.);settle(h,c).await?;let wheel_after=state(h,c)?;anyhow::ensure!(saved(&wheel_after,"gain")==1.&&wheel_after["undo"].as_u64()==wheel_before["undo"].as_u64().map(|n|n+1),"wheel did not coalesce: {wheel_after}");
    input(h,"q","1.239",c).await?;anyhow::ensure!(saved(&state(h,c)?,"q")==1.24);input(h,"gain","99",c).await?;anyhow::ensure!(saved(&state(h,c)?,"gain")==24.);input(h,"gain","0",c).await?;
    click(h,"dsp-workspace-knob-q-0-face",c)?;key(h,"shift-up",c)?;settle(h,c).await?;anyhow::ensure!(saved(&state(h,c)?,"q")==1.25);shot(h,c,&out,"edited")?;
    let edited=state(h,c)?;h.update(c,|a,_,cx|{a.apply_theme_and_menu(twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,twilight_theme::ThemeMode::Dark,false,cx);a.sync_shell_chrome(cx);})?;settle(h,c).await?;shot(h,c,&out,"dark")?;
    let parameter=parameter_editor(h,c,&out).await?;
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"duringDrag":during,"afterDrag":after,"fineDrag":fine,"wheelPreview":wheel_preview,"wheelAfter":wheel_after,"final":edited,"parameterEditor":parameter,"backend":"bridge-pcm"}))?)?;Ok::<_,anyhow::Error>(())
}.await;if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=fs::write(out.join("failure-state.json"),serde_json::to_vec_pretty(&state(h,c).unwrap_or_default()).unwrap());let _=shot(h,c,&out,"failure");}let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|cx|cx.quit());}).detach();
}
