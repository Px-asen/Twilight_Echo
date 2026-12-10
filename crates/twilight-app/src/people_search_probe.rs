#[path = "people_personal_probe.rs"]
mod people_personal_probe;
#[path = "performance_editor_probe.rs"]
mod performance_editor_probe;
use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_core::twilight_db::{
    self,
    library::{TrackInput, upsert_tracks},
};
type H = WindowHandle<TwilightDesktopApp>;
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,_,cx|{
 let node=v.local_pages.read(cx).people_search.as_ref().ok_or_else(||anyhow::anyhow!("panel not mounted: {:?}",v.local_pages.read(cx).model.search_query))?.read(cx);
 Ok(json!({"scope":node.scope,"page":node.page,"selected":node.selected,"card":node.card,"error":node.error,"cardError":node.card_error,"loading":node.loading,"view":node.detail_frame}))
})?
}
async fn wait(h: H, pred: impl Fn(&Value) -> bool, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..35 {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if pred(&s) {
            // The worker can publish during frame()'s final timer. Draw the accepted
            // state before capturing pixels or looking up the next pointer target.
            cx.update_window(h.into(), |_, w, cx| {
                hidden(w)?;
                cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| a.elements.clear());
                w.refresh();
                w.simulate_next_frame(cx);
                let _ = w.draw(cx);
                Ok::<_, anyhow::Error>(())
            })??;
            let settled = state(h, cx)?;
            if pred(&settled) {
                return Ok(settled);
            }
        }
    }
    anyhow::bail!("people search did not settle: {}", state(h, cx)?)
}
fn snap(h: H, out: &std::path::Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = state(h, cx)?;
    h.update(cx,|_,w,cx|{hidden(w)?;let b=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
 fs::write(out.join(format!("gpui-{name}.json")),serde_json::to_vec_pretty(&json!({"read":s,"positions":b.iter().filter(|(key,_)|key.starts_with("people-")).collect::<std::collections::BTreeMap<_,_>>()}))?)?;
 w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;Ok(())})?
}
async fn exercise(
    h: H,
    out: &std::path::Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    frame(h, cx).await?;
    click(h, "catalog-search-input", cx)?;
    for k in ["n", "o", "c", "t", "u", "r", "n", "e"] {
        key(h, k, cx)?;
    }
    wait(h, |v| v["page"]["total"] == 13, cx).await?;
    snap(h, out, "library", cx)?;
    click(h, "people-next", cx)?;
    wait(
        h,
        |v| {
            v["page"]["offset"] == 10 && v["page"]["items"].as_array().is_some_and(|x| x.len() == 3)
        },
        cx,
    )
    .await?;
    snap(h, out, "next", cx)?;
    click(h, "people-scope", cx)?;
    frame(h, cx).await?;
    click(h, "people-scope-opt-1", cx)?;
    let s = wait(
        h,
        |v| v["scope"] == "catalog" && v["page"]["total"] == 15 && v["page"]["offset"] == 0,
        cx,
    )
    .await?;
    snap(h, out, "catalog", cx)?;
    let idx = s["page"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|i| i["id"] == "noct-perf")
        .unwrap();
    click(h, &format!("people-item-{idx}"), cx)?;
    wait(
        h,
        |v| v["card"]["detail"]["entity"]["kind"] == "performance",
        cx,
    )
    .await?;
    snap(h, out, "performance", cx)?;
    people_personal_probe::reveal(h, "people-collapse", cx).await?;
    click(h, "people-collapse", cx)?;
    wait(h, |v| v["selected"] == "", cx).await?;
    // Simulate a revision landing between user pagination and its authorized DB read.
    rt.app().db().write(|tx| {
        tx.execute(
            "UPDATE music_exploration_state SET revision=revision+1 WHERE id=1",
            [],
        )?;
        Ok(())
    })?;
    click(h, "people-next", cx)?;
    wait(
        h,
        |s| s["error"].as_str().is_some_and(|v| v.contains("变化")) && s["page"].is_null(),
        cx,
    )
    .await?;
    snap(h, out, "stale", cx)?;
    click(h, "people-retry", cx)?;
    wait(h, |v| v["page"]["total"] == 15, cx).await?;
    // A stored relation's actual license expires while the view is open. The stale page must disappear.
    let time = now_epoch_ms() + 3500;
    rt.app().db().write(|tx|{tx.execute("UPDATE music_exploration_relations SET payload=json_set(payload,'$.usage',json(?1)) WHERE id='noct-written'",[json!({"display":true,"cache":true,"expiresAt":time}).to_string()])?;tx.execute("UPDATE music_exploration_state SET revision=revision+1 WHERE id=1",[])?;Ok(())})?;
    wait(
        h,
        |s| s["error"].as_str().is_some_and(|v| v.contains("到期")) && s["page"].is_null(),
        cx,
    )
    .await?;
    snap(h, out, "expired", cx)?;
    click(h, "people-retry", cx)?;
    wait(h, |s| s["error"] == "" && s["page"]["total"] == 15, cx).await?;
    snap(h, out, "retried", cx)?;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        profile.path(),
        None,
    ))?;
    let executor = tokio::runtime::Runtime::new()?;
    executor.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.watch_library = false;
        s.smtc_enabled = false;
        s.onboarding_completed = true;
    })?;
    let db = rt.app().db();
    upsert_tracks(
        db,
        &[TrackInput {
            id: "noct-track".into(),
            title: "Nocturne".into(),
            artist: "AE".into(),
            source: "local".into(),
            file_path: profile
                .path()
                .join("Nocturne.flac")
                .to_string_lossy()
                .into(),
            ..Default::default()
        }],
    )?;
    db.write(|c|{c.execute_batch("DELETE FROM catalog_pending WHERE track_id='noct-track'; INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('noct-source','noct-source','local','noct-track','noct-rec','{}','indexed');")?;
 c.execute_batch(include_str!("../../../scripts/fixtures/people-search.sql"))?; Ok(())})?;
    twilight_db::exploration_store::save_performance(
        db,
        "noct-work",
        Some("noct-perf"),
        "Nocturne 00",
        &["noct-rec".into()],
    )?;
    if std::env::var_os("TWILIGHT_GPUI_PERFORMANCE_PROBE").is_some() {
        performance_editor_probe::seed(db)?;
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move |cx| {
            let res = async {
                let h = cx.update(|cx| {
                    let mut opts = main_window_options(cx);
                    opts.show = false;
                    opts.focus = false;
                    opts.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1264.), px(727.)),
                    )));
                    cx.open_window_sync(opts, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            v.runtime = Some(rt.clone());
                            v.apply_theme_and_menu(
                                BuiltInThemePresetId::TwilightEchoDefault,
                                ThemeMode::Dark,
                                false,
                                cx,
                            );
                            v.navigate_to_page("allSongs", cx);
                            v.refresh_library(cx);
                            v
                        })
                    })
                })?;
                let exercised = if std::env::var_os("TWILIGHT_GPUI_PERSONAL_PEOPLE_PROBE").is_some() {
                    people_personal_probe::exercise(h, &out, &rt, cx).await
                } else if std::env::var_os("TWILIGHT_GPUI_PERFORMANCE_PROBE").is_some() {
                    performance_editor_probe::exercise(h, &out, &rt, cx).await
                } else {
                    exercise(h, &out, &rt, cx).await
                };
                if exercised.is_err() { let _ = snap(h, &out, "failure", cx); }
                exercised?;
                h.update(cx, |_, w, _| w.remove_window())?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(res);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("incomplete search run"))?
}
