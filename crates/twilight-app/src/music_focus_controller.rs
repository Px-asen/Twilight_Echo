use super::*;
use twilight_pages::music_focus::{Event, Panel};
impl TwilightDesktopApp {
    pub(crate) fn attach_music_focus(&mut self, cx: &mut Context<Self>) {
        let (visible, existing, query, preset) = {
            let local = self.local_pages.read(cx);
            let c = &local.model.curation;
            (
                local.model.detail_section == LibraryDetailSection::MusicFocus
                    && local.model.route == LocalPageRoute::SongList
                    && c.legacy_focus_ast.is_none(),
                local.music_focus.clone(),
                c.original_focus_query.clone(),
                c.focus_presets
                    .iter()
                    .find(|p| Some(&p.id) == c.active_focus_preset_id.as_ref())
                    .cloned(),
            )
        };
        if let Some(panel) = existing {
            if panel.read(cx).visible != visible {
                panel.update(cx, |p, cx| {
                    p.visible = visible;
                    p.act(
                        "setContext",
                        serde_json::json!([if visible { "music-focus" } else { "inactive" }]),
                        cx,
                    );
                    cx.notify();
                });
            }
            if visible {
                if let (Some(query), Some(preset)) = (query, preset)
                    && panel.read(cx).loaded.as_ref() != Some(&preset.id)
                {
                    panel.update(cx, |p, cx| p.load(query, preset.id, preset.name, cx));
                }
            }
            return;
        }
        if !visible {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let panel = cx.new(|_| Panel::new());
        cx.subscribe(&panel, move |app, panel, event: &Event, cx| {
            if let Event::Call { id, op, args, .. } = event
                && op == "legacy.open"
            {
                panel.update(cx, |p, cx| p.reply(*id, Ok(serde_json::Value::Null), cx));
                app.reload_focus_presets(cx);
                app.handle_local_action(
                    LocalPagesAction::Curation(
                        twilight_pages::local_pages::CurationAction::FocusLoadPreset(
                            args.as_str().unwrap_or_default().into(),
                        ),
                    ),
                    cx,
                );
                return;
            }
            let weak = panel.downgrade();
            let rt = rt.clone();
            let event = event.clone();
            let (id, op, args, request, cancel) = match event {
                Event::Observe => (
                    None,
                    "observe".into(),
                    serde_json::Value::Null,
                    None,
                    Arc::new(std::sync::atomic::AtomicBool::new(false)),
                ),
                Event::Call {
                    id,
                    op,
                    args,
                    request_id,
                    cancel,
                } => (Some(id), op, args, request_id, cancel),
            };
            let mutation = matches!(op.as_str(), "create" | "rename" | "update" | "delete");
            let job = gpui_tokio::Tokio::spawn(cx, async move {
                rt.native_focus_request(&op, args, request, cancel).await
            });
            cx.spawn(async move |app, cx| {
                let result = job
                    .await
                    .map_err(|e| (e.to_string(), "FAILED".into()))
                    .and_then(|v| v);
                if mutation && result.is_ok() {
                    let _ = app.update(cx, |app, cx| app.reload_focus_presets(cx));
                }
                let _ = weak.update(cx, |p, cx| {
                    if let Some(id) = id {
                        p.reply(id, result, cx)
                    } else {
                        p.observe(result.map_err(|e| e.0), cx)
                    }
                });
            })
            .detach();
        })
        .detach();
        self.local_pages.update(cx, |p, cx| {
            p.music_focus = Some(panel.clone());
            cx.notify();
        });
        panel.update(cx, |p, cx| {
            if let (Some(query), Some(preset)) = (query, preset) {
                p.load(query, preset.id, preset.name, cx);
            }
            p.start(cx);
        });
    }
}
