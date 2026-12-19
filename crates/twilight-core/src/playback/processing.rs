use super::*;

impl PlaybackCoordinator {
    /// Routes a new audio output config via `tae::OutputRouter`.
    pub fn apply_output_config(&self, config: OutputConfig) -> CoreResult<OutputRouteOutcome> {
        let _guard=self.transport_serial.lock();
        self.stop_output_test();
        let Some(stack)=self.native() else{
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "音频引擎不可用",
                    "Audio engine is unavailable",
                )
                .into(),
            ));
        };
        stack.router.apply_output_config(config).map_err(Into::into)
    }

    /// Applies DSP processing settings & graph atomically via `tae::DspOrchestrator`.
    pub fn apply_dsp_state(
        &self,
        processing: AudioProcessingSettings,
        graph: DspGraphConfig,
        wait_ack: bool,
    ) -> CoreResult<DspGraphStatus> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack
            .dsp
            .apply_state(processing, graph, wait_ack)
            .map_err(Into::into)
    }

    /// Starts equal-loudness A/B audition on `DspAuditionManager`.
    pub fn start_dsp_audition(
        &self,
        source: &str,
        start_seconds: f64,
        end_seconds: f64,
        processing: AudioProcessingSettings,
        graph: DspGraphConfig,
        crossfade_ms: u32,
    ) -> CoreResult<AuditionStatus> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack
            .audition
            .measure_and_calibrate(
                source,
                start_seconds,
                end_seconds,
                processing,
                graph,
                crossfade_ms,
            )
            .map_err(Into::into)
    }

    /// Switches A/B audition branch (`A` dry reference vs `B` processed).
    pub fn select_audition_branch(&self, branch: AuditionBranch) -> CoreResult<AuditionStatus> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.select(branch).map_err(Into::into)
    }

    /// Ends A/B audition (`keep_processed = true` commits candidate graph).
    pub fn end_dsp_audition(&self, keep_processed: bool) -> CoreResult<AuditionStatus> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.end(keep_processed).map_err(Into::into)
    }

    /// Acquires a demand-counted spectrum/waveform visualization lease (`TAE_SetVisualizationDemand`).
    pub fn acquire_visualization_lease(&self) -> CoreResult<VisualizationLease> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.vis_tap.acquire().map_err(Into::into)
    }

    /// Samples spectrum/waveform visualization frame from `VisualizationTap`.
    pub fn sample_visualization(
        &self,
        options: &VisualizationOptions,
    ) -> CoreResult<VisualizationData> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.vis_tap.capture(options).map_err(Into::into)
    }

    /// Triggers AutoMix 6-step transition analysis between current and next 2-slot items.
    pub fn prepare_automix_transition(
        &self,
        mode: AutoMixMode,
        allow_stem_enhancement: bool,
    ) -> CoreResult<Option<AutoMixPipelineOutcome>> {
        let Some(stack) = self.native.get() else {
            return Ok(None);
        };
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        let Some(w) = win else {
            return Ok(None);
        };
        let (Some(cur), Some(nxt)) = (w.current.as_ref(), w.next.as_ref()) else {
            return Ok(None);
        };
        let cur_item = self.native_record_item(cur);
        let nxt_item = self.native_record_item(nxt);
        let outcome =
            stack
                .automix
                .prepare_transition(mode, &cur_item, &nxt_item, allow_stem_enhancement)?;
        Ok(Some(outcome))
    }

    /// Lists all managed DSP assets (IR, EQ correction, VST3 preset/state).
    pub fn dsp_assets_list(&self) -> Vec<tae::DspAssetRecord> {
        self.dsp_assets.lock().list().to_vec()
    }

    /// Adopt a legacy server inventory into the canonical managed asset owner.
    pub fn adopt_dsp_assets(&self, records: Vec<tae::DspAssetRecord>) -> CoreResult<()> {
        let mut assets = self.dsp_assets.lock();
        assets.adopt(records)?;
        if let Some(stack) = self.native.get() {
            for (id, path) in assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(())
    }

    pub(crate) fn import_dsp_asset_bytes(&self,kind:tae::DspAssetKind,name:&str,bytes:&[u8])->CoreResult<tae::DspAssetRecord>{
        let rec=self.dsp_assets.lock().import_bytes(kind,name,name,bytes)?;
        if rec.kind==tae::DspAssetKind::ImpulseResponse && let Some(stack)=self.native.get(){stack.dsp.register_ir_asset(rec.id.clone(),rec.path.clone());}
        Ok(rec)
    }

    /// Imports a managed DSP asset file into content-addressed storage and registers IR paths.
    pub fn import_dsp_asset(
        &self,
        kind: tae::DspAssetKind,
        source_path: &Path,
        custom_name: Option<&str>,
    ) -> CoreResult<tae::DspAssetRecord> {
        let rec = self
            .dsp_assets
            .lock()
            .import_file(kind, source_path, custom_name)?;
        if rec.kind == tae::DspAssetKind::ImpulseResponse
            && let Some(stack) = self.native.get()
        {
            stack.dsp.register_ir_asset(rec.id.clone(), rec.path.clone());
        }
        Ok(rec)
    }

    /// Removes a managed DSP asset if unreferenced by `settings.dsp_scenes` or the active rack.
    pub fn remove_dsp_asset(&self, asset_id: &str, settings: &AppSettings) -> CoreResult<()> {
        let active_graph = self.native.get().map(|s| s.dsp.graph());
        self.dsp_assets
            .lock()
            .remove(asset_id, &settings.dsp_scenes, active_graph.as_ref())?;
        Ok(())
    }

    /// Exports scenes and referenced managed assets into a `.tedsp` Stored-ZIP archive.
    pub fn export_tedsp(&self, name: &str, settings: &AppSettings) -> CoreResult<Vec<u8>> {
        let assets = self.dsp_assets.lock();
        tae::export_tedsp_archive_bytes(
            name,
            &settings.dsp_scenes,
            settings.dsp_pinned_scene_id.clone(),
            assets.list(),
        )
        .map_err(Into::into)
    }

    /// Imports a `.tedsp` Stored-ZIP archive into the managed asset library and returns imported scenes.
    pub fn import_tedsp(&self, bytes: &[u8]) -> CoreResult<tae::TedspImportOutcome> {
        let mut assets = self.dsp_assets.lock();
        let outcome = tae::import_tedsp_archive(bytes, &mut assets)?;
        if let Some(stack) = self.native.get() {
            for (id, path) in assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(outcome)
    }

    /// Scans all configured VST3 directories via `twilight-vst3-scanner.exe`.
    pub fn scan_vst3_plugins(&self) -> CoreResult<Vec<tae::Vst3PluginEntry>> {
        let locale = self.resolved_locale();
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                    .into(),
            ));
        };
        if !stack.vst3.is_enabled() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "VST3 插件支持已关闭，请先在资料库启用 VST3",
                "VST3 plugin support is disabled; enable VST3 in Library first",
            )));
        }
        let _ = stack.vst3.scan_all_discovered();
        Ok(stack.vst3.list_entries())
    }

    /// Returns whether VST3 plugin hosting & scanning are globally enabled.
    #[must_use]
    pub fn vst3_enabled(&self) -> bool {
        self.native
            .get()
            .is_none_or(|s| s.vst3.is_enabled())
    }

    /// Enables or disables VST3 plugin hosting & scanning, re-materializing active DSP state if needed.
    pub fn set_vst3_enabled(&self, enabled: bool) {
        if let Some(stack) = self.native.get() {
            stack.vst3.set_enabled(enabled);
            let rack = stack.dsp.rack_state();
            if rack
                .graph
                .nodes
                .iter()
                .any(|n| n.node_type == tae::types::DspNodeType::Vst3Plugin)
            {
                let _ = stack.dsp.apply_state(rack.processing, rack.graph, false);
            }
        }
    }

    /// Returns currently cataloged VST3 plugins.
    pub fn vst3_entries(&self) -> Vec<tae::Vst3PluginEntry> {
        self.native
            .get()
            .map(|s| s.vst3.list_entries())
            .unwrap_or_default()
    }

    /// Returns configured VST3 scan directories.
    pub fn vst3_scan_roots(&self) -> Vec<PathBuf> {
        self.native
            .get()
            .map(|s| s.vst3.scan_roots())
            .unwrap_or_default()
    }

    /// Adds a VST3 scan root directory.
    pub fn add_vst3_scan_root(&self, root: PathBuf) {
        if let Some(stack) = self.native.get() {
            stack.vst3.add_scan_root(root);
        }
    }

    /// Removes a VST3 scan root directory.
    pub fn remove_vst3_scan_root(&self, root: &Path) {
        if let Some(stack) = self.native.get() {
            stack.vst3.remove_scan_root(root);
        }
    }

    /// Clears quarantine for a VST3 module path, class ID, or SHA-256 digest.
    pub fn unquarantine_vst3(&self, key: &str) {
        if let Some(stack) = self.native.get() {
            stack.vst3.unquarantine(key);
        }
    }

    /// Enables or disables a cataloged VST3 plugin.
    pub fn set_vst3_plugin_enabled(&self, key: &str, enabled: bool) {
        if let Some(stack) = self.native.get() {
            stack.vst3.set_plugin_enabled(key, enabled);
        }
    }

    /// Resolves the best-matching `DspScene` for the current device/track context.
    pub fn resolve_dsp_scene_for_context(
        &self,
        settings: &AppSettings,
        source_kind: Option<&str>,
        sample_rate_hz: Option<u32>,
        channel_layout: Option<&str>,
    ) -> Option<tae::DspScene> {
        let stack = self.native.get()?;
        stack.dsp.set_scenes(settings.dsp_scenes.clone());
        stack.dsp.pin_scene(settings.dsp_pinned_scene_id.clone());
        let committed = stack.router.committed_config();
        let backend = match committed.output {
            tae::types::OutputBackend::WasapiExclusive
            | tae::types::OutputBackend::WasapiShared => "wasapi",
            ref b => b.as_str(),
        }
        .to_string();
        let device_id = committed.device_id;
        stack.dsp.resolve_scene_for_context(&tae::DspSceneContext {
            device_id: Some(device_id.as_str()),
            backend: Some(backend.as_str()),
            channel_layout,
            source_kind,
            sample_rate_hz,
            genre: None,
        })
    }

    pub(super) fn sync_auto_dsp_scene_if_changed(&self, stack: &NativeAudioStack, info: &PlaybackInfo) {
        let source_kind = if info.output_info.is_dsd { "dsd" } else { "pcm" };
        let layout = match info.source_channels {
            1 => "mono",
            6 => "5.1",
            8 => "7.1",
            _ => "stereo",
        };
        let committed = stack.router.committed_config();
        let backend = match committed.output {
            tae::types::OutputBackend::WasapiExclusive
            | tae::types::OutputBackend::WasapiShared => "wasapi",
            ref b => b.as_str(),
        };
        let sig = format!(
            "{}|{}|{}|{}|{}|{}",
            committed.device_id,
            backend,
            layout,
            source_kind,
            info.source_sample_rate,
            info.dsd_mode
        );
        {
            let mut prev = self.last_scene_ctx_sig.lock();
            if *prev == sig {
                return;
            }
            *prev = sig;
        }
        let ctx = tae::DspSceneContext {
            device_id: Some(committed.device_id.as_str()),
            backend: Some(backend),
            channel_layout: Some(layout),
            source_kind: Some(source_kind),
            sample_rate_hz: (info.source_sample_rate > 0).then_some(info.source_sample_rate),
            genre: None,
        };
        let matched = stack.dsp.resolve_scene_for_context(&ctx).filter(|scene| {
            stack.dsp.pinned_scene_id().as_deref() == Some(scene.id.as_str())
                || !scene.rules().is_empty()
                || scene.device_match.is_some()
                || scene.genre_match.is_some()
        });
        let rack = stack.dsp.rack_state();
        let Some(matched) = matched.filter(|scene| {
            rack.scene_id.as_deref() != Some(scene.id.as_str()) || stack.dsp.take_active_scene_dirty()
        }) else {
            // The same scene can cross from Native/DoP to PCM without a rule change.
            if let Err(error) = stack.dsp.sync_scene_transport(info) {
                self.last_scene_ctx_sig.lock().clear();
                tracing::warn!(%error, "Could not refresh DSP after transport change");
            }
            return;
        };
        stack.dsp.set_active_scene_id(Some(matched.id.clone()));
        let mut proc = rack.processing;
        if let Some(eq_en) = matched.equalizer_enabled {
            proc.eq_enabled = eq_en;
        }
        if let Some(cf_en) = matched.crossfeed_enabled {
            proc.crossfeed_enabled = cf_en;
        }
        let _ = stack.dsp.apply_state(proc, matched.graph, false);
    }

    pub(crate) fn group_automix_coordinator(&self,leader:tae::Engine)->Arc<TwilightAutoMixCoordinator>{self.automix.group_coordinator(leader,self.native.get())}
    /// Returns a non-blocking AutoMix & Demucs Stems UI projection snapshot.
    pub fn automix_snapshot(
        &self,
        settings: &AppSettings,
        live_info: Option<&PlaybackInfo>,
    ) -> AutoMixUiSnapshot {
        self.automix.snapshot(settings, live_info)
    }

    /// Ensures initial cached stem capability detection has run without forcing re-probe.
    pub fn ensure_automix_capabilities(&self) -> tae::AutoMixStemCapabilities {
        self.automix.ensure_capabilities()
    }

    /// Runs a fresh `probe.py` stem capability check across candidate directories.
    pub fn probe_automix_stems(&self) -> tae::AutoMixStemCapabilities {
        self.automix.refresh_capabilities()
    }

    /// Starts non-blocking background Demucs stem pack ZIP installation.
    pub fn start_automix_stem_install(
        &self,
        zip_path: PathBuf,
        settings_store: Arc<crate::settings::SettingsStore>,
        enable_after_install: bool,
    ) -> tae::AutoMixStemInstallStatus {
        self.automix
            .start_install(zip_path, settings_store, enable_after_install)
    }

    /// Cancels an active stem pack installation.
    pub fn cancel_automix_stem_install(&self) -> tae::AutoMixStemInstallStatus {
        self.automix.cancel_install()
    }

    /// Dismisses a finished/failed/cancelled stem pack install status banner.
    pub fn dismiss_automix_stem_install(&self) {
        self.automix.dismiss_install();
    }

    /// Clears all cached stem separation entries.
    pub fn clear_automix_stem_cache(&self) -> CoreResult<u64> {
        self.automix.clear_stem_cache()
    }

    /// Trims cached stem separation entries to `max_mib` MiB (`0` clears cache).
    pub fn trim_automix_stem_cache(&self, max_mib: u32) -> CoreResult<u64> {
        self.automix.trim_stem_cache(max_mib)
    }
}
