use super::*;
use twilight_core::tae;

fn spectrum(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.update(|cx| {
        serde_json::from_str(
            &cx.global::<twilight_ui::audit::NativeUiAudit>().values["dsp-workspace-peq-spectrum"],
        )
        .map_err(Into::into)
    })
}
fn sample(h: H, c: &mut AsyncApp, levels: Vec<f64>, active: bool) -> anyhow::Result<()> {
    h.update(c, |a, _, cx| {
        let shared = a.shared.clone();
        let mut model = shared.lock().unwrap();
        super::super::dsp_workspace_controller::accept_spectrum_sample(
            &mut a.dsp_domain,
            &mut model.dsp_workspace.overview,
            &tae::types::VisualizationData {
                spectrum: levels,
                sample_rate: 48000,
                active,
                ..Default::default()
            },
        );
        cx.notify();
    })?;
    Ok(())
}
fn motion(h: H, c: &mut AsyncApp, tier: u32) -> anyhow::Result<()> {
    h.update(c, |a, _, cx| {
        let preference = match tier {
            0 => twilight_core::MotionPreference::Off,
            120 => twilight_core::MotionPreference::Reduced,
            _ => twilight_core::MotionPreference::Full,
        };
        a.runtime
            .as_ref()
            .unwrap()
            .app()
            .update_settings(|s| s.motion_preference = preference)?;
        a.sync_shell_chrome(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn highest(v: &Value, key: &str) -> f64 {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_f64)
        .fold(0., f64::max)
}

async fn exercise(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<Value> {
    use twilight_ui::workspaces::dsp_workspace::{AudioWorkspaceTab, EqBandModel, EqMode};
    h.update(c, |a, w, cx| {
        a.set_active_tool(Some(TitleBarTool::Dsp), cx);
        let shared = a.shared.clone();
        let mut m = shared.lock().unwrap();
        m.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
        m.dsp_workspace.eq_mode = EqMode::Parametric;
        m.dsp_workspace.eq_bands = vec![EqBandModel::peak(1000., 0., 1.)];
        m.dsp_workspace.eq_enabled = true;
        m.dsp_workspace.selected_band_idx = 0;
        crate::capture::present_motion_fixture(w, 1264., 1050.)
    })??;
    crate::app_controller::navigation_motion_probe::resize(h, 1264., 1050., c).await?;
    motion(h, c, 120)?;
    sample(h, c, vec![0.; 2048], false)?;
    settle(h, c).await?;
    anyhow::ensure!(
        spectrum(h, c)?["levels"].as_array().unwrap().is_empty(),
        "inactive input drew a spectrum"
    );
    shot(h, c, out, "inactive")?;
    let input: Vec<_> = (0..2048)
        .map(|i| {
            let hz = i as f64 / 2047. * 24000.;
            (0.12
                + 0.73 * (-((hz - 1000.) / 130.).powi(2)).exp()
                + 0.39 * (-((hz - 7200.) / 900.).powi(2)).exp())
            .min(1.)
        })
        .collect();
    sample(h, c, input.clone(), true)?;
    settle(h, c).await?;
    let projected = spectrum(h, c)?;
    anyhow::ensure!(
        projected["levels"].as_array().unwrap().len() == 720
            && highest(&projected, "levels") > 0.75
            && projected["moving"] == false
    );
    anyhow::ensure!(
        (projected["rawDb"][0].as_f64().unwrap() + 78.).abs() < 0.0001,
        "native sample was not converted to dB"
    );
    click(h, "dsp-workspace-peq-settings", c)?;
    settle(h, c).await?;
    shot(h, c, out, "settings-default")?;
    click(h, "dsp-workspace-peq-range-trigger", c)?;
    settle(h, c).await?;
    key(h, "home", c)?;
    settle(h, c).await?;
    click(h, "dsp-workspace-peq-speed-trigger", c)?;
    settle(h, c).await?;
    key(h, "end", c)?;
    settle(h, c).await?;
    let changed = spectrum(h, c)?;
    anyhow::ensure!(
        changed["range"] == 60 && changed["speed"] == "slow",
        "range/speed selection: {changed}"
    );
    shot(h, c, out, "settings-edited")?;
    click(h, "dsp-workspace-peq-settings", c)?;
    settle(h, c).await?;
    click(h, "dsp-workspace-peq-peak-hold", c)?;
    settle(h, c).await?;
    click(h, "dsp-workspace-peq-freeze", c)?;
    settle(h, c).await?;
    let frozen = spectrum(h, c)?;
    sample(h, c, vec![0.1; 2048], true)?;
    settle(h, c).await?;
    anyhow::ensure!(
        spectrum(h, c)?["levels"] == frozen["levels"],
        "freeze did not retain curve"
    );
    click(h, "dsp-workspace-peq-freeze", c)?;
    settle(h, c).await?;
    let held = spectrum(h, c)?;
    anyhow::ensure!(
        highest(&held, "levels") < 0.11 && highest(&held, "peaks") > 0.75,
        "held peaks lost: {held}"
    );
    shot(h, c, out, "peak-hold")?;
    click(h, "dsp-workspace-peq-peak-clear", c)?;
    settle(h, c).await?;
    anyhow::ensure!(highest(&spectrum(h, c)?, "peaks") < 0.11);
    click(h, "dsp-workspace-peq-peak-hold", c)?;
    settle(h, c).await?;
    motion(h, c, 280)?;
    sample(h, c, vec![0.8; 2048], true)?;
    for _ in 0..4 {
        settle(h, c).await?;
    }
    sample(h, c, vec![0.1; 2048], true)?;
    draw(h, c)?;
    let falling = spectrum(h, c)?;
    anyhow::ensure!(
        falling["moving"] == true
            && highest(&falling, "levels") > 0.1
            && highest(&falling, "levels") < 0.8
    );
    shot(h, c, out, "slow-release")?;
    motion(h, c, 0)?;
    draw(h, c)?;
    let no_motion = spectrum(h, c)?;
    anyhow::ensure!(no_motion["moving"] == false && highest(&no_motion, "levels") < 0.11);
    sample(h, c, vec![0.; 2048], false)?;
    settle(h, c).await?;
    anyhow::ensure!(spectrum(h, c)?["levels"].as_array().unwrap().is_empty());
    shot(h, c, out, "stopped")?;
    Ok(
        json!({"passed":true,"input":input,"projected":projected,"changed":changed,"held":held,"falling":falling,"motionOff":no_motion}),
    )
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move |c| {
        let result = exercise(h, c, &out).await.and_then(|result| {
            fs::write(out.join("result.json"), serde_json::to_vec_pretty(&result)?)
                .map_err(Into::into)
        });
        if let Err(error) = &result {
            let _ = fs::write(out.join("failure.txt"), format!("{error:#}"));
            let _ = fs::write(
                out.join("failure-state.json"),
                serde_json::to_vec_pretty(&spectrum(h, c).unwrap_or_default()).unwrap(),
            );
            let _ = shot(h, c, &out, "failure");
        }
        let _ = c.update_window(h.into(), |_, w, _| w.remove_window());
        let _ = rt.app().prepare_shutdown();
        *done.lock().unwrap() = Some(result);
        c.update(|cx| cx.quit());
    })
    .detach();
}
