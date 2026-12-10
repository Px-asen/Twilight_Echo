//! Output controls commit on the native route lane, or through the acknowledged rack for DSP fields.
use super::*;
use twilight_core::{
    AppCore,
    playback::OutputChange,
    tae::types::{OutputBackend, TargetSampleRate},
};
use twilight_shell::hifi_output::{Action, Deck, Field};
type Receipt = Result<(Deck, bool), String>;
fn read(app: &AppCore) -> Receipt {
    let n = app.playback().native().ok_or("音频引擎尚未就绪")?;
    let choices = app
        .playback()
        .output_choices(app.settings())
        .map_err(|e| e.to_string())?;
    let mut d = Deck::project(
        &app.settings().snapshot(),
        &n.dsp.rack_state().graph.output_stage,
        choices.console_devices,
    );
    d.error = choices.warning.unwrap_or_default();
    Ok((d, choices.exclusive_available))
}
fn parse<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_value(serde_json::Value::String(s.into())).map_err(|_| "无效的输出选项".into())
}
fn edit(app: &AppCore, field: Field, v: &str) -> Result<(), String> {
    let pb = app.playback();
    let route = match field {
        Field::Backend => Some(OutputChange::Backend(OutputBackend::from_wire(v))),
        Field::Device => {
            return pb
                .edit_output(app.settings(), Some(v), None)
                .map_err(|e| e.to_string());
        }
        Field::Buffer => Some(OutputChange::BufferFrames(
            v.parse().map_err(|_| "无效的缓冲区帧数")?,
        )),
        Field::PcmToDsd => Some(OutputChange::PcmToDsd(parse(v)?)),
        Field::Routing => Some(OutputChange::Routing(parse(v)?)),
        _ => None,
    };
    if let Some(change) = route {
        return pb
            .edit_output_parameter(app.settings(), change)
            .map_err(|e| e.to_string());
    }
    let native = pb.native().ok_or("音频引擎不可用，设置未更改")?;
    let base = native.dsp.rack_state();
    let mut next = base.clone();
    match field {
        Field::Crossfade => {
            let sec: f64 = v.parse().map_err(|_| "无效的交叉淡入时长")?;
            if !(0.0..=12.0).contains(&sec) {
                return Err("交叉淡入时长超出范围".into());
            }
            next.processing.crossfade_seconds = sec
        }
        Field::Dsd => next.processing.dsd_output_mode = parse(v)?,
        Field::Policy if matches!(v, "pcm-fallback" | "exact" | "downrate") => {
            next.processing.dsd_rate_policy = v.into()
        }
        Field::Target => {
            next.graph.output_stage.target_sample_rate = if v == "device" {
                TargetSampleRate::Device
            } else {
                TargetSampleRate::Hz(
                    v.parse::<u32>()
                        .ok()
                        .filter(|n| [44100, 48000, 88200, 96000, 176400, 192000].contains(n))
                        .ok_or("无效的目标采样率")?,
                )
            }
        }
        Field::Quality => next.graph.output_stage.resampler_quality = parse(v)?,
        Field::Dither => next.graph.output_stage.dither = parse(v)?,
        _ => return Err("无效的输出选项".into()),
    }
    app.save_dsp_rack(&base, next)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
impl TwilightDesktopApp {
    pub(super) fn output_deck_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self.shell.read(cx).model.hifi.output.busy {
            return;
        }
        self.shell.update(cx, |s, cx| {
            s.model.hifi.output.busy = true;
            s.model.hifi.output.error.clear();
            cx.notify()
        });
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = tokio::task::spawn_blocking(move || {
                let app = rt.app();
                if let Action::Set(field, value) = action {
                    edit(app, field, &value)?;
                }
                read(app)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x);
            push_event(&q, AppEvent::OutputDeckReady(Box::new(r)));
        })
        .detach();
    }
    pub(super) fn output_deck_ready(&mut self, r: Receipt, cx: &mut Context<Self>) {
        self.shell.update(cx, |s, cx| {
            let h = &mut s.model.hifi;
            match r {
                Ok((mut deck, available)) => {
                    deck.read_revision=h.output.read_revision.wrapping_add(1);
                    h.output = deck;
                    h.signal.exclusive_available = available;
                    h.signal.capabilities_loaded = true;
                }
                Err(e) => {
                    h.output.busy = false;
                    h.output.error = e;
                }
            }
            cx.notify()
        });
        self.last_telemetry_poll = Instant::now() - Duration::from_millis(501);
    }
}
