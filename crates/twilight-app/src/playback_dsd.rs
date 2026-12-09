use twilight_core::{
    AppCore, AppSettings, CoreError, CoreResult,
    playback::{OutputChange, OutputChoices},
    tae::{DsdMode, PcmToDsd, PlaybackInfo},
};
use twilight_ui::workspaces::settings_workspace::{
    PlaybackDsdDevice, PlaybackDsdModel as Model, PlaybackSettingsCommand as C,
};

pub(super) fn project(s: &AppSettings, m: &mut Model) {
    m.mode = s.audio_processing.dsd_output_mode.as_str().into();
    let r = &s.audio_processing.dsd_route;
    m.enabled = r.enabled;
    m.backend = r.backend.clone();
    m.device = r.device.clone();
    m.apply_to_pcm_to_dsd = r.apply_to_pcm_to_dsd;
    m.strict_passthrough = r.strict_passthrough;
    m.pcm_to_dsd = serde_json::to_value(s.audio_output_config.pcm_to_dsd_mode)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
}
pub(super) fn inventory(c: &OutputChoices, m: &mut Model) {
    m.backends = c
        .backends
        .iter()
        .filter(|b| b.available && matches!(b.id.as_str(), "asio" | "alsa"))
        .map(|b| (b.id.clone(), b.label.clone()))
        .collect();
    m.devices = c
        .all_devices
        .iter()
        .filter(|d| !d.id.is_empty())
        .map(|d| PlaybackDsdDevice {
            id: d.id.clone(),
            label: if d.label.is_empty() {
                d.name.clone()
            } else {
                d.label.clone()
            },
            backend: d.backend.clone(),
            proxy: twilight_core::tae::types::is_dsd_proxy_device(d),
        })
        .collect();
}
pub(super) fn project_runtime(info: &PlaybackInfo, m: &mut Model) {
    let d = &info.output_info.diagnostics;
    m.runtime_active = d.dsd_route_override_active;
    m.runtime_status = if d.dsd_route_override_active {
        let target = [d.dsd_route_backend.as_str(), d.dsd_route_device.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
        if target.is_empty() {
            "DSD 正经由兼容层路由输出".into()
        } else {
            format!("DSD 正经由兼容层路由输出：{target}")
        }
    } else if !d.dsd_route_fallback_reason.is_empty() {
        format!(
            "兼容层路由未生效，已回退主输出：{}",
            d.dsd_route_fallback_reason
        )
    } else {
        String::new()
    };
}
pub(super) fn apply(app: &AppCore, c: &C) -> CoreResult<()> {
    if let C::Select(key, value) = c
        && key == "pcmToDsdMode"
    {
        let mode = match value.as_str() {
            "off" => PcmToDsd::Off,
            "dsd64" => PcmToDsd::Dsd64,
            "dsd128" => PcmToDsd::Dsd128,
            "dsd256" => PcmToDsd::Dsd256,
            _ => return Err(CoreError::invalid_arg("无效的 PCM → DSD 模式")),
        };
        return app
            .playback()
            .edit_output_parameter(app.settings(), OutputChange::PcmToDsd(mode));
    }
    let n = app
        .playback()
        .native()
        .ok_or_else(|| CoreError::NotFound("音频引擎尚未就绪".into()))?;
    let base = n.dsp.rack_state();
    let mut draft = base.clone();
    let r = &mut draft.processing.dsd_route;
    match c {
        C::DsdRouteEnabled(on) => r.enabled = *on,
        C::DsdRouteUpsampling(on) => r.apply_to_pcm_to_dsd = *on,
        C::DsdRouteStrict(on) => r.strict_passthrough = *on,
        C::Select(key, value) if key == "dsdOutputMode" => {
            draft.processing.dsd_output_mode = match value.as_str() {
                "auto" => DsdMode::Auto,
                "pcm" => DsdMode::Pcm,
                "dop" => DsdMode::Dop,
                "native" => DsdMode::Native,
                _ => return Err(CoreError::invalid_arg("无效的 DSD 直通模式")),
            };
        }
        C::Select(key, value) if key == "dsdRouteBackend" => {
            let value = value.trim();
            if !value.is_empty()
                && !n.engine.enumerate_backends()?.iter().any(|b| {
                    b.available && b.id == value && matches!(b.id.as_str(), "asio" | "alsa")
                })
            {
                return Err(CoreError::invalid_arg(
                    "所选 DSD 路由后端不可用，请刷新设备列表",
                ));
            }
            r.backend = value.into();
            r.device.clear();
        }
        C::Select(key, value) if key == "dsdRouteDevice" => {
            let value = value.trim();
            let backend = if r.backend.is_empty() {
                app.settings()
                    .snapshot()
                    .audio_output
                    .as_str()
                    .trim_end_matches("-exclusive")
                    .trim_end_matches("-shared")
                    .to_owned()
            } else {
                r.backend.clone()
            };
            if !value.is_empty()
                && !n.engine.enumerate_devices()?.iter().any(|d| {
                    d.id == value
                        && (d.backend == backend
                            || d.id.to_lowercase().starts_with(&format!("{backend}:")))
                })
            {
                return Err(CoreError::invalid_arg(
                    "所选 DSD 路由设备不可用，请刷新设备列表",
                ));
            }
            r.device = value.into();
        }
        _ => return Err(CoreError::invalid_arg("未知 DSD 设置操作")),
    }
    r.normalize();
    app.save_dsp_rack(&base, draft)?;
    Ok(())
}
