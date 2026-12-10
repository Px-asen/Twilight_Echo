//! Engine quick switches use the same confirmed output and rack transactions as Settings.
use super::*;
use twilight_shell::hifi_signal::Switch;
impl TwilightDesktopApp {
    pub(super) fn refresh_signal_capabilities(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.shell
            .update(cx, |s, _| s.model.hifi.signal.capabilities_loaded = false);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = tokio::task::spawn_blocking(move || {
                rt.app()
                    .playback()
                    .output_choices(rt.app().settings())
                    .map(|v| v.exclusive_available)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|v| v.map_err(|e| e.to_string()));
            push_event(&queue, AppEvent::SignalAvailability(r));
        })
        .detach();
    }
    pub(super) fn signal_switch(&mut self, k: Switch, on: bool, cx: &mut Context<Self>) {
        if self.shell.read(cx).model.hifi.signal.pending {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.shell.update(cx, |sh, cx| {
            sh.model.hifi.signal.pending = true;
            sh.model.hifi.signal.error.clear();
            cx.notify()
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result =
                tokio::task::spawn_blocking(move || Self::apply_signal_switch(rt.app(), k, on))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|x| x);
            push_event(&queue, AppEvent::SignalSwitched(result));
        })
        .detach();
    }
    fn apply_signal_switch(
        app: &twilight_core::AppCore,
        k: Switch,
        on: bool,
    ) -> Result<(), String> {
        if k == Switch::Exclusive {
            return app
                .playback()
                .confirm_exclusive(app.settings(), on)
                .map_err(|e| e.to_string());
        }
        let n = app
            .playback()
            .native()
            .ok_or("音频引擎不可用，设置未更改")?;
        let base = n.dsp.rack_state();
        let mut next = base.clone();
        match k {
            Switch::Gapless => next.processing.gapless = on,
            Switch::ClipGuard => next.processing.clip_guard = on,
            Switch::Dsp => {
                next.processing.dsp_enabled = on;
                next.processing.direct_mode = !on;
                next.graph.enabled = on;
                next.graph.bypass_all = !on;
            }
            Switch::Exclusive => unreachable!(),
        }
        app.save_dsp_rack(&base, next)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    pub(super) fn signal_switched(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        self.shell.update(cx, |sh, cx| {
            sh.model.hifi.signal.pending = false;
            sh.model.hifi.signal.error = result.err().unwrap_or_default();
            cx.notify()
        });
        self.last_telemetry_poll = Instant::now() - Duration::from_millis(501);
    }
}
