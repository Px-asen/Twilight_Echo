//! Side-by-side desktop preview packages and their offline installation check.
use anyhow::{Context as _, ensure};
use gpui::{AppContext as _, WindowOptions};
use serde_json::json;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae};
use twilight_win32::updater::AppUpdateSnapshot;

pub(crate) fn is_preview_package() -> bool {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("gpui-preview.txt")))
        .is_some_and(|p| p.is_file())
}

/// Called once on the main thread, before starting GPUI or spawning the audio host.
pub fn configure_preview_profile() -> anyhow::Result<()> {
    if is_preview_package() && env::var_os("TWILIGHT_GPUI_PROFILE").is_none() {
        #[cfg(windows)]
        let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("Windows LOCALAPPDATA is unavailable")?)
            .join("TwilightEchoGPUI");
        #[cfg(unix)]
        let (root, _) = crate::unix_profile::directories()?;
        let profile = root.join("portable-preview");
        unsafe { env::set_var("TWILIGHT_GPUI_PROFILE", profile) };
    }
    Ok(())
}

pub(crate) fn update_status() -> AppUpdateSnapshot {
    let mut snapshot = AppUpdateSnapshot::default();
    snapshot.preferences.auto_check = false;
    snapshot.manual_update_instructions = Some(if cfg!(unix) && !is_preview_package() {
        "请使用当前安装渠道更新，源码版可在更新代码后重新构建。".into()
    } else {
        format!("将新版 {} 便携包解压到新文件夹，即可继续使用原有资料。", twilight_ui::PRODUCT_NAME)
    });
    snapshot
}

fn require_package_path(resolved: Option<PathBuf>, expected: &Path) -> anyhow::Result<()> {
    let resolved = resolved.with_context(|| format!("could not locate {}", expected.display()))?;
    ensure!(
        resolved.canonicalize()? == expected.canonicalize()?,
        "{} resolved outside the package: {}",
        expected.display(),
        resolved.display()
    );
    Ok(())
}

/// Opens a fresh, invisible GPUI window with the production root and a disposable SQLite
/// library. Runs without a single-instance pipe, tray, global hotkeys, or sound device.
pub fn check(out: PathBuf) -> anyhow::Result<()> {
    let exe = env::current_exe()?;
    let root = exe.parent().context("executable has no parent")?;
    let res = root.join("resources");
    require_package_path(
        tae::host::locate_audio_host_exe(),
        &root.join(format!("twilight-audio-host{}", env::consts::EXE_SUFFIX)),
    )?;
    require_package_path(
        twilight_core::twilight_plugins::runtime::worker_host::locate_plugin_host_exe(),
        &root.join(format!("twilight-plugin-host{}", env::consts::EXE_SUFFIX)),
    )?;
    require_package_path(
        twilight_core::hub::resolve_default_remote_static_root(),
        &res.join("remote"),
    )?;
    require_package_path(
        tae::automix::resolve_automix_stems_resource_dir(),
        &res.join("automix-stems"),
    )?;
    require_package_path(
        tae::automix::resolve_7za_exe(),
        &res.join("automix-stems").join(if cfg!(windows) { "7za.exe" } else { "7zz" }),
    )?;
    #[cfg(target_os = "linux")]
    ensure!(root.join("twilight-webview").is_file(), "the embedded browser helper is missing from the package");
    for name in [
        "plugin-index/plugins.json",
        "plugin-index/trusted-publishers.json",
        "remote/index.html",
        "remote/remote.js",
        "remote/remote.css",
    ] {
        ensure!(
            res.join(name).metadata()?.len() > 0,
            "empty resources/{name}"
        );
    }
    fs::create_dir(&out).with_context(|| {
        format!(
            "choose a new directory for the installation report: {}",
            out.display()
        )
    })?;
    let profile = tempfile::tempdir()?;
    unsafe {
        env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
    }
    let executor = tokio::runtime::Runtime::new()?;
    let (rt,mut report) = executor.block_on(async {
        let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(profile.path(), None))?;
        rt.plugin_manager().set_isolation_mode(twilight_core::twilight_plugins::runtime::manager::PluginIsolationMode::StrictWorker);
        rt.app().update_settings(|s| {
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.watch_library = false;
        })?;
        let engine = Arc::new(tae::Engine::new()?);
        let pid = engine.host_pid().context("the isolated package audio process did not start")?;
        rt.app().attach_native_engine(engine.clone())?;
        let info = engine.playback_info()?;
        ensure!(info.output_info.actual_backend == "bridge-pcm", "disposable audio route not active");
        let caps = engine.capabilities()?;
        rt.plugin_manager().discover_plugins().await?;
        let provider = rt.list_plugins().await.into_iter().find(|d| d.built_in && d.manifest.id == "com.twilightecho.provider.ncm").context("bundled NetEase provider missing")?;
        ensure!(provider.paths.manifest_path.canonicalize()?.starts_with(res.join("plugins").canonicalize()?), "provider loaded outside the package");
        rt.plugin_manager().ensure_plugin_active(&provider.manifest.id).await?;
        let worker=rt.plugin_manager().worker_diagnostics(Some(&provider.manifest.id)).await.into_iter().next().context("plugin worker diagnostics missing")?;
        ensure!(worker.alive && worker.isolation_mode=="subprocess" && worker.pid.is_some_and(|pid|pid!=std::process::id()),"bundled provider did not start in an isolated worker: {worker:?}");
        let market = rt.load_plugin_market_cached_or_bundled().await?;
        ensure!(!market.entries.is_empty(), "bundled index is empty");
        let state = json!({"executable":exe, "cwd":env::current_dir()?, "audioHostPid":pid,"audioRoute":info.output_info.actual_backend,"engineVersion":caps.version,
            "asioHelperProtocolVersion":caps.features.asio_helper_protocol_version,
            "provider":provider.manifest.id,"providerManifest":provider.paths.manifest_path,"pluginHostPid":worker.pid,"pluginIsolation":worker.isolation_mode,"indexedPlugins":market.entries.len(),"temporaryProfile":true});
        Ok::<_,anyhow::Error>((rt,state))
    })?;
    report["appName"] = json!(twilight_ui::PRODUCT_NAME);
    report["appVersion"] = json!(env!("CARGO_PKG_VERSION"));
    report["platform"] = json!(env::consts::OS);
    report["previewPackage"] = json!(is_preview_package());
    #[cfg(windows)]
    {
        report["appUserModelId"] = json!(twilight_win32::app_identity::WINDOWS_APP_USER_MODEL_ID);
        report["shaderDelivery"] = json!("embedded-dxbc");
    }
    #[cfg(unix)]
    {
        report["shaderDelivery"] = json!(if cfg!(target_os = "macos") { "embedded-metallib" } else { "embedded-wgsl" });
    }
    report["embeddedBrowser"] = json!(twilight_win32::webview_host::is_webview2_available());
    report["screenshot"] = json!("window.png");
    let result: Arc<Mutex<Option<anyhow::Result<()>>>> = Arc::new(Mutex::new(None));
    let slot = result.clone();
    let view_runtime = rt.clone();
    let image_path = out.join("window.png");
    let report_path = out.join("installation-check.json");
    gpui_platform::application().run(move |cx| {
        let result = (|| {
            gpui_tokio::init(cx);
            crate::fonts::register_bundled_fonts(cx)?;
            crate::desktop_session::SessionContext::new(Some(view_runtime), None, update_status())
                .publish(cx);
            let options = WindowOptions {
                show: false,
                focus: false,
                ..crate::app_controller::main_window_options(cx)
            };
            let h = cx.open_window_sync(options, |w, cx| {
                cx.new(|cx| crate::app_controller::TwilightDesktopApp::new(None, w, cx))
            })?;
            cx.update_window(h.into(), |_, w, cx| { let _ = w.draw(cx); })?;
            Ok::<_,anyhow::Error>(h)
        })();
        let h = match result {
            Ok(h) => h,
            Err(error) => {
                record_check_result(&slot, Err(error));
                cx.quit();
                return;
            }
        };
        cx.spawn(async move |cx| {
            // The shipping onboarding view enters over 320 ms. Let GPUI process its normal
            // animations and image tasks instead of treating a half-faded first paint as the UI.
            cx.background_executor().timer(std::time::Duration::from_millis(480)).await;
            let result = cx.update_window(h.into(), |_, w, cx| {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        GetForegroundWindow, IsWindowVisible,
                    };
                    let hwnd =
                        crate::capture::extract_window_hwnd(w).context("no native window")?;
                    ensure!(
                        !unsafe { IsWindowVisible(hwnd) }.as_bool()
                            && unsafe { GetForegroundWindow() } != hwnd,
                        "diagnostic window became visible"
                    );
                }
                let _ = w.draw(cx);
                let image = w.render_to_image()?;
                let first = image.pixels().next().context("empty GPU frame")?;
                ensure!(image.pixels().any(|pixel| pixel != first && pixel[3] != 0), "native window rendered no content");
                image.save(&image_path)?;
                Ok::<_, anyhow::Error>(())
            }).and_then(|inner|inner);
            // The report must exist before quitting: on macOS `App::quit` ends the process from
            // inside the platform run loop, so nothing after `run()` executes there.
            let result = result.and_then(|()| {
                report["hiddenWindowDrawn"] = json!(true);
                fs::write(&report_path, serde_json::to_vec_pretty(&report)?)?;
                Ok(())
            });
            record_check_result(&slot, result);
            cx.update(|cx|cx.quit());
        }).detach();
    });
    let drawn = result
        .lock()
        .unwrap()
        .take()
        .context("native window did not initialize")?;
    executor.block_on(rt.shutdown_async())?;
    drawn?;
    Ok(())
}

/// Stores the installation check outcome. On macOS `App::quit` runs `-[NSApplication terminate:]`,
/// which ends the process with status 0 without returning from `Platform::run`, so an error has to
/// be printed and turned into a non-zero exit status before the run loop stops.
fn record_check_result(slot: &Mutex<Option<anyhow::Result<()>>>, result: anyhow::Result<()>) {
    #[cfg(target_os = "macos")]
    if let Err(error) = &result {
        eprintln!("installation check failed: {error:#}");
        std::process::exit(1);
    }
    *slot.lock().unwrap() = Some(result);
}
