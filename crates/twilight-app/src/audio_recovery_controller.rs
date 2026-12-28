use super::settings_controller::Event;
use crate::app_controller::*;
use twilight_core::playback::AudioRecoveryKind as Kind;
use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;

impl TwilightDesktopApp {
    pub(super) fn audio_recovery_command(
        &mut self,
        command: C,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            command,
            C::RestartAudio
                | C::RestartWindowsAudio
                | C::ConfirmWindowsAudio(_)
                | C::ExportAudioDiagnostics
                | C::DismissAudioDiagnostics(_)
        ) {
            return false;
        }
        let Some(rt) = self.runtime.clone() else {
            return true;
        };
        if let C::DismissAudioDiagnostics(revision) = command {
            if let Ok(mut state) = self.shared.lock() {
                let m = &mut state.settings_workspace.playback.recovery;
                if m.export_revision == revision {
                    m.export_path.clear();
                    m.export_error.clear();
                }
            }
            cx.notify();
            return true;
        }
        if self
            .shared
            .lock()
            .is_ok_and(|s| s.settings_workspace.playback.pending)
        {
            return true;
        }
        if let C::ConfirmWindowsAudio(false) = command {
            rt.app().playback().cancel_audio_recovery();
            self.refresh_settings_projection();
            cx.notify();
            return true;
        }
        if matches!(command, C::ConfirmWindowsAudio(true))
            && rt.app().playback().audio_recovery_state().phase
                != twilight_core::playback::AudioRecoveryPhase::Confirming
        {
            return true;
        }
        if matches!(command, C::RestartWindowsAudio) {
            if !matches!(rt.app().playback().confirm_audio_recovery(), Ok(true)) {
                return true;
            }
            self.refresh_settings_projection();
            cx.notify();
            let title = rt.app().t("audioRecovery.windows.confirm");
            let detail = rt.app().t("audioRecovery.windows.impact");
            let prompt = window.prompt(
                gpui::PromptLevel::Warning,
                &title,
                Some(&detail),
                &[
                    gpui::PromptButton::Cancel(rt.app().t("audioRecovery.cancel").into()),
                    gpui::PromptButton::Ok(rt.app().t("audioRecovery.windows.action").into()),
                ],
                cx,
            );
            let q = self.event_queue.clone();
            cx.spawn(async move |_, _| {
                push_event(
                    &q,
                    AppEvent::SettingsDomainEvent(Event::Playback(C::ConfirmWindowsAudio(
                        prompt.await == Ok(1),
                    ))),
                )
            })
            .detach();
            return true;
        }
        if matches!(command, C::ExportAudioDiagnostics) {
            let suggested = format!(
                "TwilightEcho-audio-diagnostics-{}.md",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            );
            let picker = cx.prompt_for_new_path(&rt.app().paths().data_dir, Some(&suggested));
            let q = self.event_queue.clone();
            cx.spawn(async move |_, cx| {
                if let Ok(Ok(Some(path))) = picker.await {
                    let job = cx.update(|cx| {
                        gpui_tokio::Tokio::spawn(cx, async move {
                            tokio::task::spawn_blocking(move || {
                                twilight_core::audio_diagnostics::export(rt.app(), &path)
                            })
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|r| r.map_err(|e| e.to_string()))
                        })
                    });
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::AudioDiagnosticsSaved(
                            job.await
                                .map_err(|e| e.to_string())
                                .and_then(|r| r)
                                .map(|p| p.display().to_string()),
                        )),
                    );
                }
            })
            .detach();
            return true;
        }
        let kind = if matches!(command, C::ConfirmWindowsAudio(true)) {
            Kind::WindowsServices
        } else {
            Kind::Engine
        };
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.playback.pending = true;
            s.settings_workspace.playback.error.clear();
        }
        self.settings_domain.pending_numbers.clear();
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = async {
                if !matches!(
                    rt.zones().active_zone(),
                    twilight_core::ActiveAudioZone::Local
                ) {
                    rt.app().playback().cancel_audio_recovery();
                    return Err("请先退出投屏、输出桥或同步组，再重启本机音频引擎".into());
                }
                let bridge = rt.desktop_bridge_state().await;
                if bridge.hosting {
                    rt.app().playback().cancel_audio_recovery();
                    return Err("请先关闭音频接收，再重启音频引擎".into());
                }
                tokio::task::spawn_blocking(move || {
                    let result = rt.app().recover_audio(kind, || {
                        if kind == Kind::Engine {
                            return Ok(());
                        }
                        #[cfg(unix)]
                        return Err(twilight_core::tae::TaeError::EngineOperation("Windows Audio is not available on this platform".into()));
                        #[cfg(windows)]
                        twilight_win32::audio_recovery::restart_services().map_err(|e| match e {
                            twilight_win32::audio_recovery::ServiceRecoveryError::Cancelled => {
                                twilight_core::tae::TaeError::Cancelled
                            }
                            twilight_win32::audio_recovery::ServiceRecoveryError::Timeout => {
                                twilight_core::tae::TaeError::EngineOperation(
                                    rt.app().t("audioRecovery.windows.timeout"),
                                )
                            }
                            _ => twilight_core::tae::TaeError::EngineOperation(
                                rt.app().t("audioRecovery.windows.failed"),
                            ),
                        })
                    });
                    if !matches!(
                        result,
                        Err(twilight_core::CoreError::Audio(
                            twilight_core::tae::TaeError::Cancelled
                        ))
                    ) {
                        result?;
                    }
                    crate::playback_settings::read(rt.app())
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
            }
            .await;
            push_event(
                &q,
                AppEvent::SettingsDomainEvent(Event::PlaybackReady(result)),
            );
        })
        .detach();
        true
    }
}
