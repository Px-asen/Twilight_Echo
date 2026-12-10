use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use twilight_core::twilight_db::{
    TwilightDb,
    library::{TrackInput, upsert_tracks},
};
fn seed(db: &TwilightDb) -> anyhow::Result<()> {
    upsert_tracks(
        db,
        &[TrackInput {
            id: "chamber-1".into(),
            source: "local".into(),
            file_path: "D:/fixture/Nocturne.flac".into(),
            title: "Nocturne".into(),
            artist: "Twilight Quartet".into(),
            album: "Night Sessions".into(),
            duration: 187.,
            ..Default::default()
        }],
    )?;
    db.write(|tx|{
        tx.execute_batch("INSERT INTO catalog_entities VALUES('rec-nocturne','recording','Nocturne','Twilight Quartet','source');
           INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('src-nocturne','key-nocturne','local','chamber-1','rec-nocturne','{}','indexed');
           INSERT INTO catalog_memberships VALUES('library','src-nocturne'); DELETE FROM catalog_pending WHERE track_id='chamber-1';")?;Ok(())
    })?;
    Ok(())
}
async fn reach(
    h: gpui::WindowHandle<TwilightDesktopApp>,
    id: &str,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..16 {
        frame(h, cx).await?;
        let ready = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let r = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|a| a.first())
                .copied();
            let Some([_, y, _, height]) = r else {
                return Ok::<_, anyhow::Error>(false);
            };
            if y + height / 2. > 50. && y + height / 2. < f32::from(w.viewport_size().height) - 92.
            {
                return Ok(true);
            }
            let pos = gpui::point(px(380.), px(500.));
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: pos,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: pos,
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if y < 50. { 170. } else { -170. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if ready {
            return click(h, id, cx);
        }
    }
    anyhow::bail!("cannot reach {id}")
}
async fn personal(
    h: gpui::WindowHandle<TwilightDesktopApp>,
    out: &std::path::Path,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    use twilight_core::twilight_db::PreferenceState as P;
    for (control, name, state) in [
        ("pref-refresh", "preference-initial", P::None),
        ("pref-favorite", "favorite", P::Favorite),
        ("pref-ban", "ban", P::Ban),
        ("pref-ban", "unban", P::None),
    ] {
        reach(h, &format!("ti-personal-{control}"), cx).await?;
        frame(h, cx).await?;
        h.update(cx, |v, w, cx| {
            hidden(w)?;
            let m = v
                .dialogs_host
                .read(cx)
                .model
                .track_info
                .personal_preference
                .as_ref()
                .unwrap();
            anyhow::ensure!(
                m.ready && !m.blocked && m.saved.unwrap_or(P::None) == state,
                "{name}: {m:?}"
            );
            w.render_to_image()?
                .save(out.join(format!("gpui-{name}.png")))?;
            fs::write(
                out.join(format!("personal-{name}.json")),
                serde_json::to_vec_pretty(m)?,
            )?;
            Ok::<_, anyhow::Error>(())
        })??;
    }
    for (control, name) in [
        ("tags-toggle", "manager"),
        ("tags-create-input", "create"),
        ("tags-assign-0", "assigned"),
        ("tags-chip-0", "detail"),
        ("tags-rename-0", "renamed"),
        ("tags-unassign-0", "removed"),
        ("tags-delete-0", "confirm-delete"),
        ("tags-delete-confirm", "deleted"),
    ] {
        reach(h, &format!("ti-personal-{control}"), cx).await?;
        if name == "create" || name == "renamed" {
            if name == "renamed" {
                reach(h, "ti-personal-tags-rename-input", cx).await?;
                key(h, "ctrl-a", cx)?;
            }
            let letters: &[&'static str] = if name == "create" {
                &["n", "i", "g", "h", "t"]
            } else {
                &["s", "t", "u", "d", "i", "o"]
            };
            for &k in letters {
                key(h, k, cx)?;
                frame(h, cx).await?;
            }
            key(h, "enter", cx)?;
        }
        frame(h, cx).await?;
        frame(h, cx).await?;
        h.update(cx, |v, w, cx| {
            hidden(w)?;
            let m = v
                .dialogs_host
                .read(cx)
                .model
                .track_info
                .personal_tags
                .as_ref()
                .unwrap();
            anyhow::ensure!(m.ready() && m.error.is_none(), "{name}: {m:?}");
            let s = m.snapshot.as_ref().unwrap();
            let ok = match name {
                "manager" => m.opened,
                "create" => s
                    .list
                    .as_ref()
                    .unwrap()
                    .items
                    .iter()
                    .any(|t| t.name == "night"),
                "assigned" => s.assigned.total == 1,
                "detail" => s
                    .selected
                    .as_ref()
                    .is_some_and(|d| d.members.total == 1 && d.recordings.total == 1),
                "renamed" => s.assigned.items.first().is_some_and(|t| t.name == "studio"),
                "removed" => s.assigned.total == 0,
                "confirm-delete" => m.delete.is_some(),
                "deleted" => s.list.as_ref().is_some_and(|p| p.total == 0) && s.selected.is_none(),
                _ => false,
            };
            anyhow::ensure!(ok, "{name}: {m:?}");
            w.render_to_image()?
                .save(out.join(format!("gpui-{name}.png")))?;
            fs::write(
                out.join(format!("personal-{name}.json")),
                serde_json::to_vec_pretty(m)?,
            )?;
            Ok::<_, anyhow::Error>(())
        })??;
    }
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
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move |cx| {
            let run = async {
                let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
                    profile.path(),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.music_identification.setup = Some("declined".into());
                    s.smtc_enabled = false;
                })?;
                seed(rt.app().db())?;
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
                            v.runtime = Some(rt.clone());
                            assert!(v.load_track_info_dialog("chamber-1", 0, cx));
                            v
                        })
                    })
                })?;
                frame(h, cx).await?;
                click(h, "ti-tab-curation", cx)?;
                frame(h, cx).await?;
                for (key, name, saved, draft) in [
                    ("", "initial", None, None),
                    ("ti-rating-choice-7", "draft", None, Some(7)),
                    ("ti-rating-save", "saved", Some(7), None),
                    ("ti-rating-step-3", "half-star", Some(3), None),
                    ("ti-rating-clear", "clear", None, None),
                ] {
                    if !key.is_empty() {
                        click(h, key, cx)?;
                        frame(h, cx).await?;
                    }
                    h.update(cx, |v, w, cx| {
                        hidden(w)?;
                        let m = &v.dialogs_host.read(cx).model.track_info.recording;
                        anyhow::ensure!(
                            m.ready() && m.saved() == saved && m.draft == draft,
                            "{name}: {m:?}"
                        );
                        w.render_to_image()?
                            .save(out.join(format!("gpui-{name}.png")))?;
                        fs::write(
                            out.join(format!("gpui-{name}.json")),
                            serde_json::to_vec_pretty(m)?,
                        )?;
                        Ok::<_, anyhow::Error>(())
                    })??;
                }
                personal(h, &out, cx).await?;
                h.update(cx, |_, w, _| w.remove_window())?;
                rt.app().prepare_shutdown()?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *finished.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("incomplete capture"))?
}
