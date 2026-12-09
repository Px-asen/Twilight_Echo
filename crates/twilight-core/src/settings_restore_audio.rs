//! Apply only audio fields changed by a confirmed restore. Ordinary reads and settings edits do not acquire this lane.
use super::*;
impl PlaybackCoordinator {
    pub(crate) fn with_settings_restore<T>(
        &self,
        work: impl FnOnce() -> CoreResult<T>,
    ) -> CoreResult<T> {
        let _transport = self.transport_serial.lock();
        work()
    }
    pub(crate) fn check_import_dsp_assets(
        &self,
        old: &AppSettings,
        next: &AppSettings,
        grants: &crate::settings_backup::PathGrants,
    ) -> CoreResult<()> {
        let locale = self.resolved_locale();
        let managed = self.dsp_assets_list();
        let allowed = old
            .dsp_scenes
            .iter()
            .flat_map(|s| s.graph.nodes.iter())
            .filter_map(|n| n.params.get("impulseResponsePath")?.as_str())
            .chain(std::iter::once(
                old.audio_processing.convolver_ir_path.as_str(),
            ))
            .collect::<Vec<_>>();
        for n in next.dsp_scenes.iter().flat_map(|s| s.graph.nodes.iter()) {
            if let Some(id) = n
                .params
                .get("impulseResponseAssetId")
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
            {
                if !managed
                    .iter()
                    .any(|a| a.id == id && a.kind.as_str() == "impulseResponse" && a.path.is_file())
                {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "备份中的托管脉冲响应在本机不存在",
                        "Managed impulse response referenced in backup does not exist on this device",
                    )));
                }
            } else if let Some(path) = n
                .params
                .get("impulseResponsePath")
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
                && !grants.impulse(path)
                && !allowed.iter().any(|p| *p == path)
            {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "备份的 DSP 场景引用未授权的脉冲响应文件",
                    "DSP scene in backup references an unauthorized impulse response file",
                )));
            }
        }
        Ok(())
    }
    pub(crate) fn apply_import_audio(
        &self,
        old: &AppSettings,
        next: &AppSettings,
    ) -> CoreResult<()> {
        let locale = self.resolved_locale();
        let previous = output_edit::native_config(old, None, None)?;
        let desired = output_edit::native_config(next, None, None)?;
        let output = previous != desired;
        let dsp = old.audio_processing != next.audio_processing
            || old.dsp_scenes != next.dsp_scenes
            || old.dsp_pinned_scene_id != next.dsp_pinned_scene_id
            || old.headphone_compensation != next.headphone_compensation;
        let mix = old.auto_mix_mode != next.auto_mix_mode;
        if !output && !dsp && !mix {
            return Ok(());
        }
        let Some(stack) = self.native() else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "音频引擎不可用，未应用备份中的音效设置",
                    "Audio engine is unavailable; audio effects from backup were not applied",
                )
                .into(),
            ));
        };
        if output {
            let ack = stack.router.apply_output_config(desired.clone())?;
            let family = |v: &str| {
                v.trim_end_matches("-shared")
                    .trim_end_matches("-exclusive")
                    .to_ascii_lowercase()
            };
            if ack.committed_config.exclusive != desired.exclusive
                || (!tae::router::is_default_device_alias(&desired.device_id)
                    && ack.committed_config.device_id != desired.device_id)
                || (desired.output != tae::OutputBackend::Auto
                    && family(ack.committed_config.output.as_str())
                        != family(desired.output.as_str()))
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "输出设备未确认备份中的配置",
                        "Output device did not confirm configuration from backup",
                    )
                    .into(),
                ));
            }
        }
        if mix {
            stack
                .engine
                .set_automix_mode(next.auto_mix_mode.as_wire())?;
        }
        if dsp {
            Self::restore_dsp(stack, next)?;
            if next.dsp_rack_graph.is_none()
                && next.dsp_pinned_scene_id.is_none()
                && next.audio_processing == AudioProcessingSettings::default()
            {
                stack
                    .dsp
                    .apply_classic_processing(next.audio_processing.clone(), true)?;
            }
        }
        Ok(())
    }
}
