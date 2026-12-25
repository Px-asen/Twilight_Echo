//! Read the configured rack and its real engine telemetry off the UI thread.
use super::*;
use serde_json::{Value, json};
use twilight_pages::home_signal::{SignalPanel, SignalSnapshot};
#[derive(Default)]
pub(super) struct Domain {
    pub panel: Option<Entity<SignalPanel>>,
    pub layer: Option<Entity<twilight_pages::home_signal::SignalLayer>>,
    at: Option<Instant>,
    observed: Option<(
        String,
        twilight_core::PlaybackTransportState,
        twilight_core::tae::dsp::RackState,
        twilight_core::tae::OutputConfig,
    )>,
    busy: bool,
    #[cfg(feature = "visual-tests")]
    pub wire: Option<Value>,
}
pub(super) fn read(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let playback = rt.app().playback();
    let state = playback.snapshot();
    let current = state
        .window
        .as_ref()
        .and_then(|w| w.current.as_ref())
        .map(|r| r.track_id.clone());
    let Some(n) = playback.native() else {
        return Ok(json!({"current":current,"error":"音频引擎未连接"}));
    };
    let rack = n.dsp.rack_state();
    let scenes = rt.app().settings().snapshot().dsp_scenes;
    let mut errors = Vec::new();
    let mut read_json = |r: Result<String, twilight_core::tae::TaeError>, name: &str| match r {
        Ok(s) => match serde_json::from_str::<Value>(&s) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                Value::Null
            }
        },
        Err(e) => {
            errors.push(format!("{name}: {e}"));
            Value::Null
        }
    };
    let p = read_json(n.engine.playback_info_json(), "读取播放源失败");
    let st = read_json(n.engine.dsp_graph_status_json(), "读取 DSP 状态失败");
    let scene_id = rack
        .scene_id
        .as_deref()
        .or_else(|| st["activeSceneId"].as_str());
    let scene = scene_id
        .and_then(|id| scenes.iter().find(|s| s.id == id))
        .map(|s| s.name.clone());
    let format = current
        .as_ref()
        .filter(|_| p["sourceSampleRate"].as_u64().unwrap_or(0) == 0)
        .and_then(|id| {
            twilight_core::twilight_db::library::get_track_by_id(rt.app().db(), id)
                .ok()
                .flatten()
        })
        .map(|t| t.codec);
    Ok(
        json!({"outputConfig":n.router.committed_config(),"graph":rack.graph,"scene":scene,"activeSceneId":scene_id,"scenes":scenes,"dspEnabled":rack.processing.dsp_enabled,"processing":rack.processing,"status":st,"playback":p,"current":current,"trackFormat":format,"error":errors.join(" · ")}),
    )
}
impl TwilightDesktopApp {
    pub(super) fn mount_home_signal(&mut self, cx: &mut Context<Self>) {
        if self.home_signal.panel.is_none() {
            let panel = cx.new(|cx| SignalPanel::new(cx));
            cx.observe(&panel, |_, _, cx| cx.notify()).detach();
            self.local_pages
                .update(cx, |p, _| p.home_signal = Some(panel.clone()));
            self.home_signal.layer =
                Some(cx.new(|cx| twilight_pages::home_signal::SignalLayer::new(panel.clone(), cx)));
            self.home_signal.panel = Some(panel);
            self.poll_home_signal(cx);
        }
    }
    pub(super) fn poll_home_signal(&mut self, cx: &mut Context<Self>) {
        let (Some(rt), Some(panel)) = (self.runtime.clone(), self.home_signal.panel.clone()) else {
            return;
        };
        let shown = self.shared.lock().is_ok_and(|s| {
            s.active_tool.is_none()
                && !s.playing_page_open
                && !s.accounts_open
                && matches!(s.active_page_id.as_str(), "local-home" | "home")
        });
        let local = &self.local_pages.read(cx).model;
        if twilight_pages::local_pages::resolve_home_variant(
            local.home_page_mode,
            local.total_library_tracks,
            local.preset_id,
        ) != twilight_pages::local_pages::HomeVariant::LocalHome
        {
            return;
        }
        if !shown {
            self.home_signal.observed = None;
            return;
        }
        let p = panel.read(cx);
        let open = p.open;
        let requested = p.refresh;
        if self.home_signal.busy
            || (!requested
                && self
                    .home_signal
                    .at
                    .is_some_and(|v| v.elapsed() < Duration::from_secs(1)))
        {
            return;
        }
        self.home_signal.at = Some(Instant::now());
        // A paused graph has no meter progression. Check cheap, already cached state,
        // but do not wake the external engine or reread SQLite while it is unchanged.
        if let Some(n) = rt.app().playback().native()
            && let Some(rack) = n.dsp.try_rack_state()
        {
            // A song that is still opening holds the transport; look again on the next poll.
            let Some(state) = rt.app().playback().try_shared_snapshot() else {
                return;
            };
            let clock = state.clock.clone();
            let live = clock.state == twilight_core::PlaybackTransportState::Playing;
            let key = (
                clock.track_id,
                clock.state,
                rack,
                n.router.committed_config(),
            );
            if !open && !requested && !live && self.home_signal.observed.as_ref() == Some(&key) {
                return;
            }
            self.home_signal.observed = Some(key);
        }
        self.home_signal.busy = true;
        panel.update(cx, |p, cx| {
            p.refresh = false;
            p.loading = true;
            if p.open {
                cx.notify();
            }
        });
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let wire = tokio::task::spawn_blocking(move || read(&rt))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(&q, AppEvent::HomeSignalRead(wire));
        })
        .detach();
    }
    pub(super) fn finish_home_signal(
        &mut self,
        wire: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        self.home_signal.busy = false;
        let w = wire.unwrap_or_else(|e| json!({"error":e}));
        let snapshot = SignalSnapshot::from_native(&w);
        #[cfg(feature = "visual-tests")]
        {
            self.home_signal.wire = Some(w);
        }
        if let Some(panel) = self.home_signal.panel.clone() {
            panel.update(cx, |v, cx| v.update_data(snapshot, cx));
        }
    }
}
