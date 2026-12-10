//! Hidden Windows journal exercise. No audio engine is attached.
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::json;
use std::path::Path;

type H = WindowHandle<TwilightDesktopApp>;

fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?; w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        let p=&v.local_pages.read(cx).model;
        fs::write(out.join(format!("native-{name}.json")), serde_json::to_vec_pretty(&json!({
            "route":p.route,"rhythmRange":p.analytics_v2.rhythm_range_days,
            "trackCount":p.analytics_v2.distinct_tracks,"totalSeconds":p.analytics_v2.total_seconds,
            "rhythm":p.analytics_v2.rhythm_summary,"footprint":p.analytics_v2.footprint_days,
            "scenes":cx.global::<twilight_ui::audit::NativeUiAudit>().elements
        }))?)?;Ok::<_,anyhow::Error>(())
    })?
}
async fn reveal(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..30 {
        frame(h, cx).await?;
        let bound = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|e| e.first())
                .copied()
        });
        let b = bound.ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let midpoint = b[1] + b[3] * 0.5;
        if (110.0..600.).contains(&midpoint) {
            return Ok(());
        }
        h.update(cx, |_, w, cx| {
            hidden(w)?;
            let dy = (350. - midpoint).clamp(-450., 450.);
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(390.), px(510.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    anyhow::bail!("cannot reach {id}")
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let tmp = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", tmp.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T12:00:00Z");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        tmp.path(),
        None,
    ))?;
    let io=tokio::runtime::Runtime::new()?;
    io.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.online_lyrics_fallback = false;
        s.smtc_enabled = false;
        s.theme = ThemeMode::Light;
    })?;
    twilight_core::twilight_db::library::upsert_tracks(
        rt.app().db(),
        &[twilight_core::twilight_db::library::TrackInput {
            id: "journal-song".into(),
            title: "海面".into(),
            artist: "暮色四重奏".into(),
            source: "local".into(),
            codec: "flac".into(),
            file_path: tmp.path().join("song.flac").to_string_lossy().to_string(),
            ..Default::default()
        }],
    )?;
    let days = [
        ("2026-08-28", 300.),
        ("2026-10-18", 960.),
        ("2026-11-21", 420.),
        ("2026-11-23", 840.),
        ("2026-11-24", 1200.),
    ];
    for (day, seconds) in days {
        rt.app().stats().record_playback_event(
            &twilight_core::ListeningEventInput {
                stat_key: "journal-session".into(),
                title: "海面".into(),
                artist: "暮色四重奏".into(),
                day_key: Some(day.into()),
                delta_seconds: seconds,
                delta_plays: 1,
                delta_skips: 0,
                delta_completions: 0,
                played_at_ms: None,
                cover: None,
                cover_source: None,
            },
            "local",
            "journal-song",
            Some(r#"{"id":"journal-song","format":"FLAC","source":"local","title":"海面"}"#),
        )?;
    }
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        cx.spawn(async move |cx| {
            let run = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(1280.), px(900.)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            ActiveThemeState::update_global(cx, |t| {
                                t.set_mode(ThemeMode::Light, false)
                            });
                            v.navigate_to_page("analytics", cx);
                            v
                        })
                    })
                })?;
                for _ in 0..24 {
                    frame(h, cx).await?;
                    if h.update(cx, |v, _, cx| {
                        v.local_pages.read(cx).model.analytics_v2.total_plays == 5
                    })? {
                        break;
                    }
                }
                anyhow::ensure!(h.update(cx, |v, _, cx| {
                    v.local_pages.read(cx).model.analytics_v2.total_seconds == 3720.
                })?);
                capture(h, &out, "overview", cx)?;
                reveal(h, "analytics-range-90d", cx).await?;
                click(h, "analytics-range-90d", cx)?;
                let queued=h.update(cx,|v,_,_|v.event_queue.lock().unwrap().iter().filter_map(|e|match e {AppEvent::Local(a)=>Some(format!("{a:?}")),_=>None}).collect::<Vec<_>>())?;
                fs::write(out.join("range-input.json"),serde_json::to_vec_pretty(&queued)?)?;
                for _ in 0..24 {
                    frame(h, cx).await?;
                    if h.update(cx, |v, _, cx| {
                        v.local_pages
                            .read(cx)
                            .model
                            .analytics_v2
                            .rhythm_summary
                            .as_ref()
                            .is_some_and(|s| s.days.len() == 90)
                    })? {
                        break;
                    }
                }
                capture(h,&out,"range-after-input",cx)?;
                let (n,range,first,inflight)=h.update(cx,|v,_,cx|{let m=&v.local_pages.read(cx).model.analytics_v2; (m.rhythm_summary.as_ref().map(|s|s.days.len()),m.rhythm_range_days,m.rhythm_summary.as_ref().and_then(|s|s.days.first().map(|d|(d.day_key.clone(),d.seconds))),v.local_domain.analytics_in_flight)})?;
                anyhow::ensure!(n==Some(90)&&first.as_ref().is_some_and(|(d,s)|d=="2026-08-28" && *s==300.),"90-day input: queued={queued:?}, projected={n:?}, requested={range}, first={first:?}, busy={inflight}");
                reveal(h, "rhythm-toggle-table", cx).await?;
                click(h, "rhythm-toggle-table", cx)?;
                frame(h, cx).await?;
                anyhow::ensure!(cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("journal-daily-rows").is_some_and(|r|r.len()==91)), "90-day table did not render its caption and all 90 dated rows");
                capture(h, &out, "ninety-days", cx)?;
                click(h, "rhythm-toggle-table", cx)?;
                reveal(h, "footprint-toggle-table", cx).await?;
                click(h, "footprint-toggle-table", cx)?;
                frame(h, cx).await?;
                reveal(h, "fp-next", cx).await?;
                click(h, "fp-next", cx)?;
                frame(h, cx).await?;
                anyhow::ensure!(cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("journal-calendar-page-2").is_some_and(|r|r.len()==31)), "second calendar page did not draw 31 rows");
                capture(h, &out, "calendar-page-two", cx)?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("capture did not finish"))?
}
