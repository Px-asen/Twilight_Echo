use twilight_core::{
    AppCore, AppSettings, CoreError, CoreResult,
    playback::{OutputChange, UpmixParameter},
    tae::ChannelRouting,
};
use twilight_ui::workspaces::settings_workspace::{
    PlaybackEngineModel, PlaybackSettingsCommand as C,
};

pub(super) fn project(s: &AppSettings, m: &mut PlaybackEngineModel) {
    let cfg = &s.audio_output_config;
    m.buffer_frames = cfg.preferred_buffer_size;
    m.routing = serde_json::to_value(cfg.routing_mode)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    m.asio_channel_start = cfg
        .device_parameters
        .get("asioOutputChannelStart")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(255) as u32
        + 1;
    m.wasapi_push = cfg
        .device_parameters
        .get("wasapiExclusivePushMode")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    m.center_gain = UpmixParameter::CenterGain.value(cfg);
    m.lfe_gain = UpmixParameter::LfeGain.value(cfg);
    m.lfe_lowpass_hz = UpmixParameter::LfeLowpassHz.value(cfg);
    m.surround_gain = UpmixParameter::SurroundGain.value(cfg);
    m.side_gain = UpmixParameter::SideGain.value(cfg);
    m.surround_delay_ms = UpmixParameter::SurroundDelayMs.value(cfg);
}
pub(super) fn apply(app: &AppCore, command: &C) -> CoreResult<()> {
    let change = match command {
        C::Select(key, value) if key == "preferredBufferSize" => OutputChange::BufferFrames(
            value
                .parse()
                .map_err(|_| CoreError::invalid_arg("缓冲帧数必须是非负整数"))?,
        ),
        C::Select(key, value) if key == "routingMode" => {
            OutputChange::Routing(match value.as_str() {
                "auto" => ChannelRouting::Auto,
                "stereo" => ChannelRouting::Stereo,
                "stereo-to-5.1" => ChannelRouting::Stereo51,
                "stereo-to-7.1" => ChannelRouting::Stereo71,
                "mono-to-stereo" => ChannelRouting::MonoStereo,
                "mono-to-multichannel" => ChannelRouting::MonoMulti,
                _ => return Err(CoreError::invalid_arg("未知声道路由")),
            })
        }
        C::Number(key, value) if key == "asioOutputChannelStart" && value.is_finite() => {
            OutputChange::AsioChannelStart((value.trunc() - 1.).clamp(0., 255.) as u32)
        }
        C::Number(key, value) => OutputChange::Upmix(
            UpmixParameter::from_key(key)
                .ok_or_else(|| CoreError::invalid_arg("未知高级引擎参数"))?,
            *value,
        ),
        C::WasapiPushMode(on) => OutputChange::WasapiPushMode(*on),
        _ => return Err(CoreError::invalid_arg("未知高级引擎设置操作")),
    };
    app.playback().edit_output_parameter(app.settings(), change)
}
