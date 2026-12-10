//! Exercise a real offline scan, holding only the first measurement until the camera and the cancel action have run.
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use twilight_pages::dialogs::maintenance::MaintenanceDialogAction;
type H = WindowHandle<TwilightDesktopApp>;

fn wav(path: &std::path::Path) -> anyhow::Result<()> {
    let n = 48000u32;
    let size = n * 2;
    let mut v = Vec::new();
    v.extend(b"RIFF");
    v.extend((36 + size).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(n.to_le_bytes());
    v.extend((n * 2).to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(size.to_le_bytes());
    for i in 0..n {
        let s = (8000. * (i as f32 * 440. * std::f32::consts::TAU / n as f32).sin()) as i16;
        v.extend(s.to_le_bytes())
    }
    fs::write(path, v)?;
    Ok(())
}
fn record(
    h: H,
    name: &str,
    dir: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(dir.join(format!("gpui-{name}.png")))?;
        let state=serde_json::to_value(&v.dialogs_host.read(cx).model.task_archive)?;
        let value=serde_json::json!({"hidden":true,"job":state["loudness"],"notices":state["notices"],"badge":v.shell.read(cx).model.active_tasks});
        fs::write(dir.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&value)?)?;
        Ok(value)})?
}
async fn until(h: H, state: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..34 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host
                .read(cx)
                .model
                .task_archive
                .loudness
                .as_ref()
                .is_some_and(|c| c.effective_state() == state && c.total == 1)
        })? {
            return Ok(());
        }
    }
    Err(anyhow::anyhow!(
        "scan did not reach {state}: {:?}",
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .task_archive
            .loudness
            .clone())?
    ))
}
fn start(h: H, cx: &mut AsyncApp) -> anyhow::Result<std::sync::mpsc::Sender<()>> {
    Ok(h.update(cx, |v, _, cx| {
        let gate = v.hold_next_loudness_measurement();
        v.handle_dialog_action(
            DialogsAction::M1Maintenance(MaintenanceDialogAction::ScanLoudness {
                write_tags: false,
            }),
            cx,
        );
        gate
    })?)
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let outcome = Arc::new(Mutex::new(None));
    let done = outcome.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx| {
            let result = async {
                let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
                    out.join("profile"),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.smtc_enabled = false;
                    s.watch_library = false;
                    s.onboarding_completed = true;
                    s.theme = twilight_theme::ThemeMode::Dark
                })?;
                rt.choose_metadata_setup(false).await?;
                let path = out.join("analysis-only.wav");
                wav(&path)?;
                twilight_core::twilight_db::library::upsert_tracks(
                    rt.app().db(),
                    &[twilight_core::twilight_db::TrackInput {
                        id: "tone".into(),
                        title: "本地测试音".into(),
                        source: "local".into(),
                        file_path: fs::canonicalize(&path)?
                            .to_string_lossy()
                            .trim_start_matches(r"\\?\")
                            .into(),
                        codec: "wav".into(),
                        duration: 1.,
                        ..Default::default()
                    }],
                )?;
                let h = cx.update(|cx| {
                    let mut opts = main_window_options(cx);
                    opts.show = false;
                    opts.focus = false;
                    cx.open_window_sync(opts, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            v.runtime = Some(rt.clone());
                            v
                        })
                    })
                })?;
                h.update(cx, |v, _, cx| v.toggle_task_archive(cx))?;
                frame(h, cx).await?;
                let initial = record(h, "idle", &out, cx)?;
                anyhow::ensure!(initial["job"].is_null());
                let gate = start(h, cx)?;
                until(h, "running", cx).await?;
                let running = record(h, "running", &out, cx)?;
                click(h, "tc-loudness-cancel", cx)?;
                until(h, "cancelling", cx).await?;
                record(h, "cancelling", &out, cx)?;
                gate.send(())?;
                until(h, "cancelled", cx).await?;
                let cancelled = record(h, "cancelled", &out, cx)?;
                anyhow::ensure!(
                    cancelled["job"]["cleared"] == true
                        && cancelled["notices"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|n| n["title"] == "响度分析：已取消"),
                    "missing cancellation notice"
                );
                let gate = start(h, cx)?;
                until(h, "running", cx).await?;
                h.update(cx, |v, _, cx| {
                    v.archive_intent(
                        v.archive.model.generation,
                        twilight_pages::dialogs::task_archive::Action::CancelLoudness(
                            running["job"]["id"].as_str().unwrap().into(),
                        ),
                        cx,
                    );
                })?;
                gate.send(())?;
                until(h, "completed", cx).await?;
                let complete = record(h, "completed", &out, cx)?;
                anyhow::ensure!(
                    running["job"]["id"] != complete["job"]["id"]
                        && complete["job"]["processed"] == 1
                        && complete["job"]["failed"] == 0
                );
                h.update(cx, |_, w, _| w.remove_window())?;
                rt.app().prepare_shutdown()?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(result);
            cx.update(|cx| cx.quit())
        })
        .detach();
    });
    outcome
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("scan capture did not finish"))?
}
