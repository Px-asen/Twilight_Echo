use super::*;
use twilight_core::twilight_db::genre_store::browse::Reader;
use twilight_pages::genre_browse::{Event, Panel};
struct ReplyError(String, bool);
impl From<String> for ReplyError {
    fn from(v: String) -> Self {
        Self(v, false)
    }
}
impl From<&str> for ReplyError {
    fn from(v: &str) -> Self {
        Self(v.into(), false)
    }
}
impl From<twilight_core::CoreError> for ReplyError {
    fn from(e: twilight_core::CoreError) -> Self {
        use twilight_core::twilight_db::DbError;
        let stale = matches!(
            e,
            twilight_core::CoreError::Db(
                DbError::GenreBrowseChanged | DbError::StaleRevision { .. }
            )
        );
        Self(e.to_string(), stale)
    }
}
impl TwilightDesktopApp {
    pub(crate) fn attach_genre_browser(&mut self, cx: &mut Context<Self>) {
        let lp = self.local_pages.read(cx);
        let visible = matches!(
            lp.model.detail_section,
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
        ) && lp.model.curation.genre_workspace_open;
        if !lp.model.curation.genre_workspace_open {
            if lp.genre_browser.is_some() {
                self.local_pages.update(cx, |p, cx| {
                    p.genre_browser.take();
                    cx.notify()
                });
            }
            return;
        }
        if let Some(p) = lp.genre_browser.clone() {
            if p.read(cx).visible != visible {
                p.update(cx, |v, cx| {
                    v.visible = visible;
                    cx.notify()
                })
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
        let cache = Arc::new(Mutex::new(None::<Reader>));
        let path = rt.app().paths().db_path.clone();
        cx.subscribe(&panel, move |app, p, e: &Event, cx| {
            let rt = rt.clone();
            let path = path.clone();
            let cache = cache.clone();
            let weak = p.downgrade();
            let event = e.clone();
            let expected = matches!(e,Event::Call{op,..} if op=="play"||op=="unified")
                .then(|| rt.app().playback().try_snapshot());
            if matches!(event, Event::Changed) {
                if app
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .genre_override_target_id
                    .is_some()
                {
                    app.reload_genres_state(cx)
                }
                cx.notify();
                return;
            }
            let task = gpui_tokio::Tokio::spawn(cx, async move {
                let reader = tokio::task::spawn_blocking(move || {
                    let mut c = cache.lock().map_err(|_| "读取器已关闭".to_owned())?;
                    if c.is_none() {
                        *c = Some(Reader::open(&path).map_err(|e| e.to_string())?)
                    }
                    Ok::<_, String>(c.as_ref().unwrap().clone())
                })
                .await
                .map_err(|e| e.to_string())??;
                match event {
                    Event::Observe => rt
                        .genre_read(reader, "status", serde_json::Value::Null)
                        .await
                        .map_err(ReplyError::from),
                    Event::Call {
                        op, args, cancel, ..
                    } => {
                        if cancel.load(std::sync::atomic::Ordering::Acquire) {
                            return Err("读取已取消".into());
                        }
                        if op == "play" || op == "unified" {
                            let seen = expected.ok_or("缺少播放请求")?;
                            let prior = clicked_playback(&rt, seen).await;
                            return rt
                                .play_genre_source(prior, reader, args, op == "unified", cancel)
                                .await
                                .map_err(ReplyError::from)
                                .and_then(|v| {
                                    serde_json::to_value(v)
                                        .map_err(|e| ReplyError::from(e.to_string()))
                                });
                        }
                        let k = match op.as_str() {
                            "tree" => "tree",
                            "browse" => "browse",
                            "members" => "members",
                            "facets" => "facets",
                            "evidence" => "evidence",
                            "override" => "override",
                            _ => return Err("未知浏览命令".into()),
                        };
                        rt.genre_read(reader, k, args)
                            .await
                            .map_err(ReplyError::from)
                    }
                    Event::Changed => unreachable!(),
                }
            });
            let id = if let Event::Call { id, .. } = e {
                Some(*id)
            } else {
                None
            };
            cx.spawn(async move |_, cx| {
                let r = task
                    .await
                    .map_err(|e| ReplyError::from(e.to_string()))
                    .and_then(|r| r);
                let _ = weak.update(cx, |p, cx| {
                    if let Some(id) = id {
                        p.reply(id, r.map_err(|e| (e.0, e.1)), cx)
                    } else {
                        match r {
                            Ok(s) => {
                                p.observed(Ok(s["revisions"].clone()), s["changed"] == true, cx)
                            }
                            Err(e) => p.observed(Err(e.0), false, cx),
                        }
                    }
                });
            })
            .detach();
        })
        .detach();
        self.local_pages.update(cx, |lp, cx| {
            lp.genre_browser = Some(panel.clone());
            cx.notify()
        });
        panel.update(cx, |p, cx| p.start(cx));
    }
}
