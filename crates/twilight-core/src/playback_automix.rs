//! Production AutoMix & Demucs Stems lifecycle observer for [`PlaybackCoordinator`].
//! Mirrors Electron's `CoreAutoMixService` + `TwilightAutoMixCoordinator` + `AutoMixStemInstaller`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tae::automix::{
    AUTOMIX_WINDOW_CACHE_CAPACITY, AutoMixPrepareContext, AutoMixStemCapabilities,
    AutoMixStemDetector, AutoMixStemInstallStatus, AutoMixStemInstaller, AutoMixStemService,
    TwilightAutoMixCoordinator, TwilightAutoMixWindowCache, clear_stem_cache,
    resolve_automix_stems_resource_dir, stem_cache_bytes, trim_stem_cache,
};
use tae::types::{AutoMixMode, PlaybackInfo, PlaybackState, QueueItem as TaeQueueItem};
use twilight_db::queue::QueuePlaybackWindow;

use super::NativeAudioStack;
use crate::error::CoreResult;
use crate::settings::{AppSettings, SettingsStore};

/// Unified AutoMix + Stems state projected to UI / `playback_settings.rs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixUiSnapshot {
    pub mode: AutoMixMode,
    pub stem_mode: String,
    pub stem_device: String,
    pub stem_cache_mib: u32,
    pub phase: String,
    pub reason: String,
    pub strategy: String,
    pub duration_seconds: f64,
    pub stem_enhanced: bool,
    pub capabilities: AutoMixStemCapabilities,
    pub stem_checking: bool,
    pub install_status: AutoMixStemInstallStatus,
    pub stem_cache_bytes: u64,
}

#[derive(Debug, Clone, Default)]
struct NativeAutoMixSnapshot {
    mode: String,
    state: String,
    reason: String,
    strategy: String,
    duration_seconds: f64,
    stem_enhanced: bool,
}

pub(crate) fn normalize_stem_mode(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("off") {
        "off".into()
    } else {
        "auto".into()
    }
}

pub(crate) fn normalize_stem_device(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gpu" => "gpu".into(),
        "cpu" => "cpu".into(),
        _ => "auto".into(),
    }
}

use crate::settings::normalize_stem_cache_mib;

pub(super) struct Observer {
    mode: RwLock<AutoMixMode>,
    stem_mode: Arc<RwLock<String>>,
    stem_device: Arc<RwLock<String>>,
    stem_cache_mib: AtomicU32,
    detector: Arc<AutoMixStemDetector>,
    stem_service: Arc<AutoMixStemService>,
    installer: Arc<AutoMixStemInstaller>,
    group_pool:std::sync::OnceLock<Arc<tae::AudioAnalysisPool>>,
    window_cache: Arc<Mutex<TwilightAutoMixWindowCache>>,
    stem_checking: AtomicBool,
    pub(super) overlay_state: Arc<RwLock<Option<(String, String)>>>,
    native_state: RwLock<NativeAutoMixSnapshot>,
    pub(super) active_signature: Arc<Mutex<Option<String>>>,
    in_flight_cancel: Mutex<Option<Arc<AtomicBool>>>,
    coordinator: Mutex<Option<Arc<TwilightAutoMixCoordinator>>>,
    synced_engine_mode: Mutex<Option<AutoMixMode>>,
}

impl Observer {
    pub fn new(session_path: &Path, settings: &AppSettings) -> Self {
        let user_data_dir = session_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let worker_dir = resolve_automix_stems_resource_dir();
        let detector = Arc::new(AutoMixStemDetector::new(
            Some(user_data_dir.clone()),
            worker_dir.clone(),
        ));
        let stem_cache_dir = user_data_dir.join("automix-stems-v2");
        let stem_service = Arc::new(AutoMixStemService::with_detector(
            Arc::clone(&detector),
            stem_cache_dir,
            worker_dir.clone(),
            std::env::temp_dir(),
        ));
        let stem_mode = normalize_stem_mode(&settings.auto_mix_stem_mode);
        let stem_device = normalize_stem_device(&settings.auto_mix_stem_device);
        let stem_cache_mib = normalize_stem_cache_mib(settings.auto_mix_stem_cache_mib);
        stem_service.set_policy(stem_mode != "off", &stem_device, stem_cache_mib);

        let installer = Arc::new(AutoMixStemInstaller::new(
            user_data_dir.clone(),
            worker_dir,
            Arc::clone(&detector),
        ));
        let window_cache = Arc::new(Mutex::new(TwilightAutoMixWindowCache::with_path(
            user_data_dir.join("twilight-automix-windows.json"),
            AUTOMIX_WINDOW_CACHE_CAPACITY,
        )));

        Self {
            mode: RwLock::new(settings.auto_mix_mode),
            stem_mode: Arc::new(RwLock::new(stem_mode)),
            stem_device: Arc::new(RwLock::new(stem_device)),
            stem_cache_mib: AtomicU32::new(stem_cache_mib),
            detector,
            stem_service,
            installer,
            group_pool:Default::default(),window_cache,
            stem_checking: AtomicBool::new(false),
            overlay_state: Arc::new(RwLock::new(None)),
            native_state: RwLock::new(NativeAutoMixSnapshot::default()),
            active_signature: Arc::new(Mutex::new(None)),
            in_flight_cancel: Mutex::new(None),
            coordinator: Mutex::new(None),
            synced_engine_mode: Mutex::new(None),
        }
    }

    pub fn group_coordinator(&self,leader:tae::Engine,stack:Option<&NativeAudioStack>)->Arc<TwilightAutoMixCoordinator>{
        let pool=stack.map(|s|s.analysis_pool.clone()).unwrap_or_else(||self.group_pool.get_or_init(||Arc::new(tae::AudioAnalysisPool::new(tae::AnalysisPoolConfig{max_workers:2,..Default::default()}))).clone());
        Arc::new(TwilightAutoMixCoordinator::with_window_cache(leader,pool,Some(self.stem_service.clone()),self.window_cache.clone()))
    }
    pub fn bind_stack(&self, stack: &NativeAudioStack, settings: &AppSettings) {
        let coord = Arc::new(TwilightAutoMixCoordinator::with_window_cache(
            (*stack.engine).clone(),
            Arc::clone(&stack.analysis_pool),
            Some(Arc::clone(&self.stem_service)),
            Arc::clone(&self.window_cache),
        ));
        *self.coordinator.lock() = Some(coord);
        self.apply_settings(settings, Some(stack));
    }

    pub fn apply_settings(&self, settings: &AppSettings, stack: Option<&NativeAudioStack>) {
        let next_mode = settings.auto_mix_mode;
        let next_stem_mode = normalize_stem_mode(&settings.auto_mix_stem_mode);
        let next_stem_device = normalize_stem_device(&settings.auto_mix_stem_device);
        let next_cache_mib = normalize_stem_cache_mib(settings.auto_mix_stem_cache_mib);

        let prev_mode = *self.mode.read();
        let prev_stem_mode = self.stem_mode.read().clone();
        let prev_stem_device = self.stem_device.read().clone();
        let prev_cache_mib = self.stem_cache_mib.load(Ordering::Acquire);

        *self.mode.write() = next_mode;
        *self.stem_mode.write() = next_stem_mode.clone();
        *self.stem_device.write() = next_stem_device.clone();
        self.stem_cache_mib.store(next_cache_mib, Ordering::Release);
        self.stem_service
            .set_policy(next_stem_mode != "off", &next_stem_device, next_cache_mib);

        if next_cache_mib == 0 {
            let _ = clear_stem_cache(self.stem_service.cache_directory());
        } else if next_cache_mib < prev_cache_mib {
            let budget = u64::from(next_cache_mib) * 1024 * 1024;
            let _ = trim_stem_cache(self.stem_service.cache_directory(), budget);
        }

        let mut engine_rejected = false;
        if let Some(s) = stack {
            let synced = *self.synced_engine_mode.lock();
            if synced != Some(next_mode) || prev_mode != next_mode {
                match s.engine.set_automix_mode(next_mode.as_wire()) {
                    Ok(()) => {
                        *self.synced_engine_mode.lock() = Some(next_mode);
                    }
                    Err(err) => {
                        tracing::warn!(
                            mode = next_mode.as_wire(),
                            error = %err,
                            "native engine rejected AutoMix mode"
                        );
                        *self.synced_engine_mode.lock() = None;
                        engine_rejected = true;
                    }
                }
            }
        }

        if prev_mode != next_mode {
            self.invalidate(stack, "mode_changed");
        } else if prev_stem_mode != next_stem_mode || prev_stem_device != next_stem_device {
            self.invalidate(stack, "stem_settings_changed");
        }
        if engine_rejected && next_mode != AutoMixMode::Off {
            *self.overlay_state.write() =
                Some(("degraded".into(), "service_unavailable".into()));
        }
    }

    pub fn sync_native_info(&self, info: &PlaybackInfo) {
        let mut st = self.native_state.write();
        st.mode = info.auto_mix_mode.clone();
        st.state = info.auto_mix_state.clone();
        st.reason = info.auto_mix_reason.clone();
        st.strategy = info.auto_mix_strategy.clone();
        st.duration_seconds = info.auto_mix_duration_seconds;
        st.stem_enhanced = info.auto_mix_stem_enhanced;
        if matches!(
            info.auto_mix_state.as_str(),
            "ready" | "mixing" | "completed"
        ) || info.auto_mix_mode == "off"
        {
            *self.overlay_state.write() = None;
        }
    }

    pub fn invalidate_if_active(&self, stack: Option<&NativeAudioStack>, reason: &str) {
        let active = self.active_signature.lock().is_some()
            || self.in_flight_cancel.lock().is_some()
            || self
                .coordinator
                .lock()
                .as_ref()
                .is_some_and(|c| c.submitted_plan_id() > 0)
            || self
                .overlay_state
                .read()
                .as_ref()
                .is_some_and(|(phase, _)| phase == "preparing");
        if active {
            self.invalidate(stack, reason);
        }
    }

    pub fn invalidate(&self, stack: Option<&NativeAudioStack>, reason: &str) {
        *self.active_signature.lock() = None;
        if let Some(cancel) = self.in_flight_cancel.lock().take() {
            cancel.store(true, Ordering::Release);
        }
        if let Some(coord) = self.coordinator.lock().as_ref() {
            coord.cancel_active();
        }
        if let Some(s) = stack {
            s.automix.cancel_active();
        }
        let mode = *self.mode.read();
        if mode == AutoMixMode::Off {
            *self.overlay_state.write() = None;
        } else {
            *self.overlay_state.write() = Some(("degraded".into(), reason.into()));
        }
    }

    pub fn observe(
        &self,
        stack: &NativeAudioStack,
        win: &QueuePlaybackWindow,
        cur_item: &TaeQueueItem,
        nxt_item: &TaeQueueItem,
        info: &PlaybackInfo,
        slots: &crate::hub::provider_audio::Slots,
    ) {
        self.sync_native_info(info);

        let mode = *self.mode.read();
        if mode == AutoMixMode::Off {
            return;
        }

        let signature = serde_json::json!([
            mode.as_wire(),
            win.queue.id,
            cur_item.id,
            cur_item.source,
            cur_item.cue_start_seconds,
            cur_item.cue_end_seconds,
            nxt_item.id,
            nxt_item.source,
            nxt_item.cue_start_seconds,
            nxt_item.cue_end_seconds,
            info.actual_sample_rate,
            info.actual_channels,
            info.actual_backend,
            info.output_info.actual_device_id,
            info.actual_output_format,
            info.output_info.buffer_size_frames,
            info.playback_rate,
        ])
        .to_string();

        if info.state == PlaybackState::Stopped {
            self.invalidate_if_active(Some(stack), "stopped");
            return;
        }
        let upcoming_match = info
            .upcoming_track
            .as_ref()
            .filter(|u| u.id == nxt_item.id && u.source == nxt_item.source);
        if !info.preload_ready || info.source != cur_item.source || upcoming_match.is_none() {
            let sig_changed = self
                .active_signature
                .lock()
                .as_deref()
                .is_some_and(|prev| prev != signature.as_str());
            let reason = if sig_changed || (info.preload_ready && upcoming_match.is_none()) {
                "next_source_changed"
            } else {
                "new_preparation"
            };
            self.invalidate_if_active(Some(stack), reason);
            return;
        }

        let submitted_id = self
            .coordinator
            .lock()
            .as_ref()
            .map_or(0, |c| c.submitted_plan_id());

        {
            let active_sig = self.active_signature.lock();
            if active_sig.as_deref() == Some(signature.as_str()) {
                let degraded_invalidation = submitted_id > 0
                    && info.auto_mix_state == "degraded"
                    && matches!(
                        info.auto_mix_reason.as_str(),
                        "output_changed"
                            | "dsp_changed"
                            | "render_plan_invalidated"
                            | "transport_changed"
                    );
                if !degraded_invalidation {
                    return;
                }
                drop(active_sig);
                self.invalidate(Some(stack), "native_plan_invalidated");
            }
        }

        // Cancel any previous in-flight preparation and start the new run non-blockingly.
        if let Some(prev_cancel) = self.in_flight_cancel.lock().take() {
            prev_cancel.store(true, Ordering::Release);
        }
        *self.active_signature.lock() = Some(signature.clone());
        let cancel_flag = Arc::new(AtomicBool::new(false));
        *self.in_flight_cancel.lock() = Some(Arc::clone(&cancel_flag));

        let existing = self.coordinator.lock().clone();
        let coord = existing.unwrap_or_else(|| {
            let c = Arc::new(TwilightAutoMixCoordinator::with_window_cache(
                (*stack.engine).clone(),
                Arc::clone(&stack.analysis_pool),
                Some(Arc::clone(&self.stem_service)),
                Arc::clone(&self.window_cache),
            ));
            *self.coordinator.lock() = Some(Arc::clone(&c));
            c
        });

        let mut effective_next = nxt_item.clone();
        if let Some(upcoming) = upcoming_match {
            if let Some(dur) = upcoming.duration_seconds.filter(|d| d.is_finite() && *d > 0.0) {
                effective_next.duration_seconds = Some(dur);
                effective_next.duration_ms = upcoming
                    .duration_ms
                    .or_else(|| Some((dur * 1_000.0).round() as u64));
            }
            if upcoming.cue_start_seconds.is_some() {
                effective_next.cue_start_seconds = upcoming.cue_start_seconds;
            }
            if upcoming.cue_end_seconds.is_some() {
                effective_next.cue_end_seconds = upcoming.cue_end_seconds;
            }
        }

        let allow_stems = self.stem_mode.read().as_str() != "off";
        let ctx = AutoMixPrepareContext {
            mode,
            current: cur_item.clone(),
            next: effective_next,
            playback: info.clone(),
            allow_stem_enhancement: allow_stems,
            allow_source_uris: false,
            background_analysis: true,
        };
        let analysis_sources = [
            slots.analysis_source(&ctx.current.source),
            slots.analysis_source(&ctx.next.source),
        ];
        let overlay = Arc::clone(&self.overlay_state);
        let cancel_flag_cb = Arc::clone(&cancel_flag);
        let cb: tae::AutoMixStateCallback = Arc::new(move |phase, reason| {
            if cancel_flag_cb.load(Ordering::Acquire) {
                return;
            }
            *overlay.write() = if phase == "off" {
                None
            } else {
                Some((phase.to_string(), reason.to_string()))
            };
        });

        let _ = thread::Builder::new()
            .name("twilight-automix-prep".into())
            .spawn(move || {
                let _ = coord.prepare_with_analysis_sources(
                    &ctx, &analysis_sources, Some(cb), Some(cancel_flag),
                );
            });
    }

    pub fn ensure_capabilities(&self) -> AutoMixStemCapabilities {
        self.stem_checking.store(true, Ordering::Release);
        let caps = self.detector.detect(false);
        self.stem_checking.store(false, Ordering::Release);
        caps
    }

    pub fn refresh_capabilities(&self) -> AutoMixStemCapabilities {
        self.stem_checking.store(true, Ordering::Release);
        let caps = self.detector.detect(true);
        self.stem_checking.store(false, Ordering::Release);
        caps
    }

    pub fn start_install(
        &self,
        zip_path: PathBuf,
        settings_store: Arc<SettingsStore>,
        enable_after_install: bool,
    ) -> AutoMixStemInstallStatus {
        let stem_service = Arc::clone(&self.stem_service);
        let stem_mode = Arc::clone(&self.stem_mode);
        let stem_device = Arc::clone(&self.stem_device);
        let active_signature = Arc::clone(&self.active_signature);
        let cache_mib = self.stem_cache_mib.load(Ordering::Acquire);
        self.installer.start_install(
            zip_path,
            Some(Box::new(move |final_status| {
                if final_status.phase == "ready" {
                    let _ = settings_store.update(|s| {
                        if enable_after_install {
                            s.auto_mix_stem_mode = "auto".into();
                            s.auto_mix_stem_device = "auto".into();
                        } else {
                            s.auto_mix_stem_mode = "off".into();
                        }
                    });
                    *stem_mode.write() = if enable_after_install {
                        "auto".into()
                    } else {
                        "off".into()
                    };
                    if enable_after_install {
                        *stem_device.write() = "auto".into();
                    }
                    let device = stem_device.read().clone();
                    stem_service.set_policy(enable_after_install, &device, cache_mib);
                    *active_signature.lock() = None;
                }
            })),
        )
    }

    pub fn cancel_install(&self) -> AutoMixStemInstallStatus {
        self.installer.cancel()
    }

    pub fn dismiss_install(&self) {
        self.installer.dismiss();
    }

    pub fn clear_stem_cache(&self) -> CoreResult<u64> {
        Ok(clear_stem_cache(self.stem_service.cache_directory())?)
    }

    pub fn trim_stem_cache(&self, max_mib: u32) -> CoreResult<u64> {
        let mib = normalize_stem_cache_mib(max_mib);
        self.stem_cache_mib.store(mib, Ordering::Release);
        let bytes = if mib == 0 {
            clear_stem_cache(self.stem_service.cache_directory())?
        } else {
            trim_stem_cache(
                self.stem_service.cache_directory(),
                u64::from(mib) * 1024 * 1024,
            )?
        };
        Ok(bytes)
    }

    pub fn snapshot(
        &self,
        settings: &AppSettings,
        live_info: Option<&PlaybackInfo>,
    ) -> AutoMixUiSnapshot {
        let mode = settings.auto_mix_mode;
        let stem_mode = normalize_stem_mode(&settings.auto_mix_stem_mode);
        let stem_device = normalize_stem_device(&settings.auto_mix_stem_device);
        let stem_cache_mib = normalize_stem_cache_mib(settings.auto_mix_stem_cache_mib);

        let native = match live_info {
            Some(info) => NativeAutoMixSnapshot {
                mode: info.auto_mix_mode.clone(),
                state: info.auto_mix_state.clone(),
                reason: info.auto_mix_reason.clone(),
                strategy: info.auto_mix_strategy.clone(),
                duration_seconds: info.auto_mix_duration_seconds,
                stem_enhanced: info.auto_mix_stem_enhanced,
            },
            None => self.native_state.read().clone(),
        };

        let overlay = self.overlay_state.read().clone();
        let (phase, reason) = if mode == AutoMixMode::Off {
            ("off".to_string(), String::new())
        } else if matches!(native.state.as_str(), "off" | "degraded" | "")
            && let Some((ov_phase, ov_reason)) = overlay.as_ref()
            && ov_phase != "ready"
        {
            (ov_phase.clone(), ov_reason.clone())
        } else if native.state == "degraded" && native.reason.is_empty() {
            ("degraded".to_string(), "new_preparation".to_string())
        } else if !native.state.is_empty() {
            (native.state.clone(), native.reason.clone())
        } else if let Some((ov_phase, ov_reason)) = overlay {
            (ov_phase, ov_reason)
        } else {
            ("degraded".to_string(), "new_preparation".to_string())
        };

        // Never block UI snapshot on probe.py if not yet probed; return cached capabilities.
        let capabilities = self.detector.cached_capabilities();
        AutoMixUiSnapshot {
            mode,
            stem_mode,
            stem_device,
            stem_cache_mib,
            phase,
            reason,
            strategy: native.strategy,
            duration_seconds: native.duration_seconds,
            stem_enhanced: native.stem_enhanced,
            capabilities,
            stem_checking: self.stem_checking.load(Ordering::Acquire),
            install_status: self.installer.status(),
            stem_cache_bytes: stem_cache_bytes(self.stem_service.cache_directory()),
        }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        if let Some(cancel) = self.in_flight_cancel.lock().take() {
            cancel.store(true, Ordering::Release);
        }
        if let Some(coord) = self.coordinator.lock().as_ref() {
            coord.cancel_active();
        }
    }
}
