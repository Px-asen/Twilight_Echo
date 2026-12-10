use super::*;
pub(super) struct Rankings {
    pub card: Option<Value>,
    pub rows: Arc<[Value]>,
    pub loading: bool,
    pub pending: bool,
    pub expanded: bool,
    pub error: String,
    pub refreshing: bool,
    pub focus: Option<gpui::FocusHandle>,
    query: Flag,
    play: Flag,
    refresh: Flag,
}
impl Default for Rankings {
    fn default() -> Self {
        Self {
            card: None,
            rows: Arc::from([]),
            loading: false,
            pending: false,
            expanded: false,
            error: String::new(),
            refreshing: false,
            focus: None,
            query: flag(),
            play: flag(),
            refresh: flag(),
        }
    }
}
impl Drop for Rankings {
    fn drop(&mut self) {
        for f in [&self.query, &self.play, &self.refresh] {
            f.store(true, Ordering::Release);
        }
    }
}
impl Rankings {
    pub(super) fn open(&self) -> bool {
        self.card.is_some()
    }
    pub(super) fn close(&mut self) {
        renew(&mut self.query);
        renew(&mut self.play);
        self.card = None;
        self.rows = Arc::from([]);
        self.error.clear();
        self.pending = false;
        self.loading = false;
        self.focus = None;
    }
}
impl Pages {
    pub(super) fn refresh_charts(&mut self, cx: &mut Context<Self>) {
        let (Some(rt), Some(ctx)) = (self.rt.clone(), self.scope.clone()) else {
            return;
        };
        self.ranks.refreshing = true;
        let f = renew(&mut self.ranks.refresh);
        let c = f.clone();
        let job =
            gpui_tokio::Tokio::spawn(cx, async move { rt.discovery_charts(&ctx, true, &c).await });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.ranks.refreshing = false;
                match res {
                    Ok(Ok(v)) => {
                        s.home.charts = v;
                        s.home.chart_error = None
                    }
                    Ok(Err(e)) => s.home.chart_error = Some(e.to_string()),
                    Err(e) => s.home.chart_error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn open_chart(
        &mut self,
        card: Value,
        autoplay: bool,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(rt), Some(ctx)) = (self.rt.clone(), self.scope.clone()) else {
            return;
        };
        let id = card["id"].clone();
        self.ranks.close();
        self.ranks.card = Some(card);
        self.ranks.loading = true;
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        self.ranks.focus = Some(focus);
        let f = renew(&mut self.ranks.query);
        let c = f.clone();
        let job =
            gpui_tokio::Tokio::spawn(
                cx,
                async move { rt.discovery_chart_tracks(&ctx, id, &c).await },
            );
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.ranks.loading = false;
                match res {
                    Ok(Ok(rows)) => {
                        s.ranks.rows = rows.into();
                        if s.ranks.rows.is_empty() {
                            s.ranks.error = "暂时没有读取到榜单歌曲，请重试".into()
                        } else if autoplay {
                            s.chart_play(0, true, cx)
                        }
                    }
                    Ok(Err(e)) => s.ranks.error = e.to_string(),
                    Err(e) => s.ranks.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        (self.signal)(Signal::Chrome);
        cx.notify()
    }
    pub(super) fn chart_play(&mut self, index: usize, replace: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(ctx), Some(id)) = (
            self.rt.clone(),
            self.scope.clone(),
            self.ranks
                .rows
                .get(index)
                .and_then(|v| v["id"].as_str())
                .map(str::to_owned),
        ) else {
            return;
        };
        let rows = self.ranks.rows.clone();
        self.ranks.pending = true;
        self.ranks.error.clear();
        let f = renew(&mut self.ranks.play);
        let c = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            if !replace {
                let snap = rt.app().playback().snapshot();
                if snap
                    .window
                    .and_then(|w| w.current)
                    .is_some_and(|cur| cur.track_id == id)
                {
                    let app = rt.app().clone();
                    tokio::task::spawn_blocking(move || {
                        if snap.clock.state == twilight_core::PlaybackTransportState::Playing {
                            app.playback().pause()
                        } else {
                            app.playback().play()
                        }
                    })
                    .await
                    .map_err(|e| twilight_core::CoreError::Conflict(e.to_string()))??;
                    return Ok(true);
                }
            }
            if !rt.discovery_chart_can_play(&ctx, &c).await? {
                return Ok(false);
            }
            let page = rt.open_discovery_section(&ctx, &rows, &c).await?;
            let res = rt
                .play_browse_recording(page.scope.clone(), index, id, json!({}), false, c)
                .await;
            let _ = rt.close_provider_browse(&page.scope).await;
            res.map(|_| true)
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.ranks.pending = false;
                match res {
                    Ok(Ok(true)) => {}
                    Ok(Ok(false)) => {
                        s.ranks.close();
                        s.login()
                    }
                    Ok(Err(e)) => s.ranks.error = e.to_string(),
                    Err(e) => s.ranks.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
