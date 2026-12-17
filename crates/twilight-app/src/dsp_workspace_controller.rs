use super::*;
use std::path::Path;
use twilight_core::tae;
use twilight_ui::workspaces::dsp_workspace::{
    AuditionBranchView, AutoEqSourceColumn, ConvolverRoutingMode, ConvolverStateView,
    DEFAULT_EQ_10_FREQUENCIES, DEFAULT_EQ_32_FREQUENCIES, DspAuditionOp, DspEqOp, DspLibraryOp,
    DspOutputStageModel, DspOverviewOp, DspSceneOp, DspTedspOp, DspVst3Op, EqResponsePoint,
    EqResponseView, ImportedFrequencyResponseView, default_eq_bands_10, default_eq_bands_32,
};

#[path = "dsp_editor_window.rs"]
pub(crate) mod dsp_editor_window;
#[path = "dsp_presentation.rs"]
mod dsp_presentation;
use dsp_presentation::{DraftRevision, SpectrumDemand};

#[derive(Debug, Clone)]
pub enum Event {
    OpraLoaded(Result<Arc<twilight_core::opra_catalog::Catalog>,String>),
    HifiTools(super::dsp_deck_controller::ToolsSelection, twilight_shell::player_bar::HifiToolsAction),
    SelectScene(String),
    SceneOp(DspSceneOp),
    NodeParam(String, String, serde_json::Value),
    ResetNodeParams(String),
    UpdateConvolver(String, ConvolverStateView),
    ImportConvolverIr(String),
    UpdateOutputStage(DspOutputStageModel),
    SetEqBandCount(usize),
    EqOp(DspEqOp),
    Undo,
    Redo,
    LibraryOp(DspLibraryOp),
    Vst3Op(DspVst3Op),
    ScanVst3,
    ScanVst3Done(Result<usize, String>),
    AssignVst3(String, String),
    SetVst3Param(String, u32, f64),
    SetVst3Page(usize),
    TedspOp(DspTedspOp),
    AuditionToggle(bool),
    AuditionBranch(AuditionBranchView),
    AuditionOp(DspAuditionOp),
    AuditionFinished(Result<tae::AuditionStatus, String>),
    OverviewOp(DspOverviewOp),
    SetBufferDraft(u32),
    ApplyBuffer(u32),
    BufferApplied(Result<u32, String>),
    OpenDetachedWindow {
        main_window: Option<gpui::AnyWindowHandle>,
        main_hwnd: Option<isize>,
        display_id: Option<gpui::DisplayId>,
    },
    FocusDetachedWindow,
    DockDetachedWindow,
    DetachedWindowClosed,
    OpenVst3Editor {
        node_id: String,
        display_id: Option<gpui::DisplayId>,
        scale_factor: Option<f32>,
    },
    CloseVst3Editor(String),
    Vst3EditorClosed(String),
    Vst3EditorResized {
        node_id: String,
        width: i32,
        height: i32,
    },
    Vst3EditorPluginResize {
        node_id: String,
        width: i32,
        height: i32,
    },
    FlushVst3AudioSync,
}

pub(crate) fn apply_assign_vst3_to_node(
    node: &mut tae::types::DspNode,
    catalog_id: &str,
    entry: Option<&tae::vst3::Vst3PluginEntry>,
) -> Result<(), String> {
    let e = entry.ok_or_else(|| format!("未找到 VST3 插件条目 ({catalog_id})，请先重新扫描插件"))?;
    let module_path = e.module_path.to_string_lossy().into_owned();
    node.params.insert("vst3ModulePath".into(), module_path.into());
    node.params.insert("vst3ClassId".into(), e.class_id.clone().into());
    node.params.insert("vst3CatalogId".into(), e.class_id.clone().into());
    node.params.insert("catalogId".into(), catalog_id.to_string().into());
    node.params.insert("classId".into(), e.class_id.clone().into());
    node.params.remove("vst3BypassReason");
    node.bypassed = false;
    node.extra.insert("vst3".into(), serde_json::json!(e));
    Ok(())
}

pub(crate) fn apply_vst3_param_to_node(
    node: &mut tae::types::DspNode,
    param_id: u32,
    norm_val: f64,
    catalog: &[tae::vst3::Vst3PluginEntry],
) -> Result<(), String> {
    let is_read_only_obj = |obj: &serde_json::Map<String, serde_json::Value>| -> bool {
        obj.get("isReadOnly")
            .or_else(|| obj.get("is_read_only"))
            .or_else(|| obj.get("readOnly"))
            .or_else(|| obj.get("read_only"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || obj
                .get("flags")
                .and_then(|v| v.as_u64())
                .is_some_and(|f| (f & 2) != 0)
    };
    let check_params = |arr: &[serde_json::Value]| -> bool {
        arr.iter().any(|item| {
            item.get("id").and_then(|v| v.as_u64()) == Some(u64::from(param_id))
                && item.as_object().is_some_and(is_read_only_obj)
        })
    };
    let read_only = node
        .extra
        .get("vst3")
        .and_then(|v| v.get("parameters"))
        .and_then(|v| v.as_array())
        .is_some_and(|arr| check_params(arr))
        || {
            let class_id = node
                .params
                .get("vst3ClassId")
                .or_else(|| node.params.get("classId"))
                .or_else(|| node.params.get("catalogId"))
                .and_then(|v| v.as_str());
            class_id.is_some_and(|cid| {
                catalog.iter().any(|e| {
                    e.class_id == cid
                        && e.parameters
                            .iter()
                            .any(|p| p.id == param_id && p.is_read_only)
                })
            })
        };
    if read_only {
        return Err(format!("VST3 参数 {param_id} 为只读属性，无法修改"));
    }
    let clamped = norm_val.clamp(0.0, 1.0);
    let mut map = node
        .params
        .get("parameters")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    map.insert(param_id.to_string(), clamped.into());
    node.params
        .insert("parameters".into(), serde_json::Value::Object(map));
    Ok(())
}

pub(crate) fn apply_auto_eq_csv_text(
    m: &mut DspWorkspaceModel,
    source_name: &str,
    text: &str,
) -> Result<(), String> {
    match tae::parse_auto_eq_csv(text, source_name) {
        Ok(parsed) => {
            let view = ImportedFrequencyResponseView {
                source_name: parsed.source_name.clone(),
                source_column: match parsed.source_column {
                    tae::AutoEqCsvColumn::Smoothed => AutoEqSourceColumn::Smoothed,
                    tae::AutoEqCsvColumn::Raw => AutoEqSourceColumn::Raw,
                },
                source_curve: parsed
                    .source_curve
                    .into_iter()
                    .map(|p| EqResponsePoint {
                        frequency: p.frequency,
                        db: p.db,
                    })
                    .collect(),
                target_curve: parsed
                    .target_curve
                    .into_iter()
                    .map(|p| EqResponsePoint {
                        frequency: p.frequency,
                        db: p.db,
                    })
                    .collect(),
            };
            m.headphone_fr = Some(view);
            m.eq_response_view = EqResponseView::Headphone;
            m.fr_import_error = None;
            m.status_message = format!("已导入耳机频响曲线：{}", parsed.source_name);
            Ok(())
        }
        Err(err) => {
            let msg = err.to_string();
            m.fr_import_error = Some(msg.clone());
            m.status_message = format!("导入 AutoEq CSV 失败：{msg}");
            Err(msg)
        }
    }
}

pub(crate) fn apply_eq_ui_op(m: &mut DspWorkspaceModel, op: &DspEqOp) -> bool {
    match op {
        DspEqOp::SetResponseView(view) => {
            m.eq_response_view = if *view == EqResponseView::Headphone && m.headphone_fr.is_none() {
                EqResponseView::Dsp
            } else {
                *view
            };
            true
        }
        DspEqOp::ClearAutoEqCsv => {
            m.headphone_fr = None;
            m.fr_import_error = None;
            m.eq_response_view = EqResponseView::Dsp;
            m.status_message = "已清除耳机频响曲线".into();
            true
        }
        _ => false,
    }
}

pub(crate) fn should_poll_vis_tap(m: &DspWorkspaceModel) -> bool {
    let peq_analyzer_active = m.active_tab == AudioWorkspaceTab::Equalizer
        && m.eq_mode == EqMode::Parametric
        && !(m.headphone_fr.is_some() && m.eq_response_view == EqResponseView::Headphone)
        && m.overview.fft_enabled;
    matches!(m.active_tab, AudioWorkspaceTab::Overview | AudioWorkspaceTab::Output) || peq_analyzer_active
}

pub(crate) fn apply_overview_op(
    domain: &mut DomainState,
    ov: &mut twilight_ui::workspaces::dsp_workspace::DspOverviewTelemetry,
    op: DspOverviewOp,
) {
    match op {
        DspOverviewOp::ToggleFft(v) => {
            if ov.fft_enabled != v {
                domain.spectrum_epoch += 1;
                ov.fft_enabled = v;
            }
        }
        DspOverviewOp::SetFftSize(sz) => {
            if ov.fft_size != sz {
                domain.spectrum_epoch += 1;
                ov.fft_size = sz;
            }
        }
        DspOverviewOp::TogglePeakHold(v) => {
            ov.peak_hold = v;
            if !v {
                domain.peak_hold_bins.clear();
                ov.peak_hold_db.clear();
            }
        }
        DspOverviewOp::TogglePause(v) => {
            if ov.paused != v {
                domain.spectrum_epoch += 1;
                ov.paused = v;
            }
        }
        DspOverviewOp::ToggleQuickTuning => ov.show_quick_tuning = !ov.show_quick_tuning,
        DspOverviewOp::ToggleDiagnostics => ov.show_diagnostics = !ov.show_diagnostics,
        DspOverviewOp::Refresh => {
            domain.spectrum_epoch += 1;
            domain.peak_hold_bins.clear();
            ov.peak_hold_db.clear();
            domain.last_vis_poll = None;
        }
    }
}

pub(super) fn accept_spectrum_sample(
    domain: &mut DomainState,
    ov: &mut twilight_ui::workspaces::dsp_workspace::DspOverviewTelemetry,
    sample: &tae::types::VisualizationData,
) {
    if !sample.active || sample.spectrum.len() < 2 {
        ov.spectrum_db.clear();
        return;
    }
    if sample.sample_rate > 0 { ov.spectrum_sample_rate_hz = sample.sample_rate; }
    ov.spectrum_db.clear();
    ov.spectrum_db
        .extend(sample.spectrum.iter().map(|level| level.clamp(0., 1.) * 100. - 90.));
    if ov.peak_hold {
        if domain.peak_hold_bins.len() != ov.spectrum_db.len() {
            domain.peak_hold_bins.clone_from(&ov.spectrum_db);
        } else {
            for (peak, level) in domain.peak_hold_bins.iter_mut().zip(&ov.spectrum_db) { *peak = peak.max(*level); }
        }
        ov.peak_hold_db.clone_from(&domain.peak_hold_bins);
    }
}

pub(crate) fn apply_tedsp_import_to_runtime(
    core: &twilight_core::AppCore,
    outcome: &tae::TedspImportOutcome,
    current_scene_id: Option<&str>,
) -> Result<(usize, Option<String>), String> {
    let imported_ids: Vec<String> = outcome.scenes.iter().map(|s| s.id.clone()).collect();
    let pinned_target = outcome.pinned_scene_id.clone();
    let count = outcome.scenes.len();
    let settings=core.settings().snapshot();
    let mut scenes=settings.dsp_scenes.clone();
    for scene in &outcome.scenes {
        if let Some(existing)=scenes.iter_mut().find(|s|s.id==scene.id){*existing=scene.clone();}
        else{scenes.push(scene.clone());}
    }
    let target_scene_id = pinned_target.or_else(|| {
        current_scene_id
            .filter(|cid| imported_ids.iter().any(|id| id == cid))
            .map(str::to_string)
    });
    if let Some(stack)=core.playback().native() {
        let base=stack.dsp.rack_state();let mut draft=base.clone();
        if let Some(ref id)=target_scene_id {
            let scene=scenes.iter().find(|s|&s.id==id).ok_or("导入包指定的场景不存在")?;
            draft.scene_id=Some(id.clone());draft.graph=scene.graph.clone();
            if let Some(on)=scene.equalizer_enabled{draft.processing.eq_enabled=on;}
            if let Some(on)=scene.crossfeed_enabled{draft.processing.crossfeed_enabled=on;}
        }
        core.save_dsp_scene_rack(&base,draft,&settings.dsp_scenes,scenes,settings.dsp_pinned_scene_id.as_deref(),outcome.pinned_scene_id.clone().or(settings.dsp_pinned_scene_id.clone())).map_err(|e|e.to_string())?;
    }else{
        // Offline import is a library edit. There is no live graph to publish.
        core.settings().try_update(|s|{
            if s.dsp_scenes!=settings.dsp_scenes||s.dsp_pinned_scene_id!=settings.dsp_pinned_scene_id{return Err(twilight_core::CoreError::Conflict("DSP 场景已更改，请重新导入".into()));}
            s.dsp_scenes=scenes;if outcome.pinned_scene_id.is_some(){s.dsp_pinned_scene_id=outcome.pinned_scene_id.clone();}Ok(())
        }).map_err(|e|e.to_string())?;
    }
    Ok((count, target_scene_id))
}

pub(crate) struct Vst3EditorSlot {
    pub(crate) class_id: String,
    pub(crate) module_path: std::path::PathBuf,
    pub(crate) session: tae::Vst3EditorSession,
    pub(crate) window: gpui::WindowHandle<twilight_windows::auxiliary::DspEditorWindow>,
    pub(crate) hwnd_raw: Option<isize>,
    pub(crate) editing_active: bool,
    pub(crate) pending_audio_sync_at: Option<Instant>,
    pub(crate) teardown: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
pub(crate) struct DomainState {
    pub(super) opra_catalog: Option<Arc<twilight_core::opra_catalog::Catalog>>,
    pub(super) opra_loading: bool,
    pub(super) opra_network: bool,
    pub(super) manual_eq_preamp_edit: bool,
    pub(crate) undo_stack: Vec<tae::dsp::RackState>,
    pub(crate) redo_stack: Vec<tae::dsp::RackState>,
    poll: Option<dsp_presentation::DspPoll>,
    spectrum_epoch: u64,
    lease_active: bool,
    pub(crate) last_vis_poll: Option<Instant>,
    pub(crate) last_status_poll: Option<Instant>,
    pub(crate) last_audition_source: Option<String>,
    pub(crate) peak_hold_bins: Vec<f64>,
    pub(crate) detached_window: Option<gpui::WindowHandle<dsp_editor_window::DetachedDspWindow>>,
    pub(crate) detached_hwnd: Option<isize>,
    pub(crate) main_window: Option<gpui::AnyWindowHandle>,
    pub(crate) main_hwnd: Option<isize>,
    pub(crate) detached_alive: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) detached_teardown: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) vst3_editors: std::collections::BTreeMap<String, Vst3EditorSlot>,
}

impl Drop for DomainState {
    fn drop(&mut self) {
        self.detached_teardown
            .store(true, std::sync::atomic::Ordering::Release);
        self.detached_alive
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(raw) = self.detached_hwnd.take() {
            twilight_windows::auxiliary::dsp_editor::post_close_hwnd_raw(raw);
        }
        for (_, mut slot) in std::mem::take(&mut self.vst3_editors) {
            slot.teardown
                .store(true, std::sync::atomic::Ordering::Release);
            if let Some(raw) = slot.hwnd_raw.take() {
                twilight_windows::auxiliary::dsp_editor::post_close_hwnd_raw(raw);
            }
            slot.session.close();
        }
    }
}

impl DomainState {
    pub(super) fn stop_polling(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        self.lease_active = false;
        self.last_vis_poll = None;
        self.last_status_poll = None;
        self.poll.take().map(dsp_presentation::DspPoll::stop)
    }
}

fn send_domain(eq: &SharedEventQueue, ev: Event) {
    push_event(eq, AppEvent::DspDomainEvent(ev));
}

fn output_latency_ms(info: &tae::types::PlaybackInfo) -> Option<f64> {
    [info.output_info.latency_ms, info.latency_ms]
        .into_iter()
        .find(|ms| ms.is_finite() && *ms > 0.)
}

fn update_meter(m: &mut DspWorkspaceModel, meter: Option<tae::types::DspMeterSnapshot>) -> bool {
    let meter = meter.filter(|v| v.updated_at > 0).unwrap_or_default();
    let ov = &mut m.overview;
    let mut changed = false;
    for (field, value) in [
        (&mut ov.lufs_integrated, meter.integrated_lufs),
        (&mut ov.lufs_momentary, meter.momentary_lufs),
        (&mut ov.lufs_short_term, meter.short_term_lufs),
        (&mut ov.true_peak_db, meter.true_peak_db),
        (&mut ov.lra_lu, meter.loudness_range_lu),
        (&mut ov.correlation, meter.correlation),
    ] {
        changed |= set_if_changed(field, value.filter(|v| v.is_finite()));
    }
    changed |= set_if_changed(&mut ov.clip_count, meter.clip_count);
    changed |= set_if_changed(&mut m.output_stage.clip_count, meter.clip_count);
    changed
}

fn set_if_changed<T: PartialEq>(value: &mut T, next: T) -> bool {
    if *value == next {
        return false;
    }
    *value = next;
    true
}

impl TwilightDesktopApp {
    pub(super) fn tick_dsp_domain(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.dsp_domain.detached_window.is_some()
            && !self
                .dsp_domain
                .detached_alive
                .load(std::sync::atomic::Ordering::Acquire)
        {
            self.dsp_domain.detached_window = None;
            self.dsp_domain.detached_hwnd = None;
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.detached_window_open = false;
            }
        } else if self.dsp_domain.detached_window.is_none()
            && let Ok(mut g) = self.shared.lock()
            && g.dsp_workspace.detached_window_open
        {
            g.dsp_workspace.detached_window_open = false;
        }

        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(stack) = rt.app().playback().native() else {
            return;
        };
        let detached_minimized = self
            .dsp_domain
            .detached_hwnd
            .is_some_and(twilight_windows::auxiliary::dsp_editor::is_hwnd_iconic_raw);

        let (dsp_visible, spectrum, want_audition_check) = self
            .shared
            .lock()
            .map(|g| {
                let m = &g.dsp_workspace;
                let main_visible = window.is_visible()
                    && g.active_tool == Some(TitleBarTool::Dsp)
                    && !m.detached_window_open;
                let detached_visible = m.detached_window_open && !detached_minimized;
                let visible = main_visible || detached_visible;
                (
                    visible,
                    (visible && should_poll_vis_tap(m)).then_some(SpectrumDemand {
                        tab: m.active_tab,
                        detached: detached_visible,
                        fft_size: m.overview.fft_size,
                        paused: m.overview.paused,
                        epoch: self.dsp_domain.spectrum_epoch,
                    }),
                    visible
                        && (m.audition.active
                            || m.open_dropdown.as_deref() == Some("audition-panel")),
                )
            })
            .unwrap_or_default();

        self.poll_dsp_presentation(&rt, stack, dsp_visible, spectrum, cx);
        if !dsp_visible
            && self.dsp_domain.last_audition_source.is_none()
            && self.dsp_domain.vst3_editors.is_empty()
        {
            return;
        }
        let info = rt.app().playback().observed_native_playback_info(None);

        if dsp_visible
            && let Ok(mut g) = self.shared.lock()
        {
            let out = &mut g.dsp_workspace.output_stage;
            let live = info.as_deref().filter(|p| p.state != tae::types::PlaybackState::Stopped);
            let mut changed = set_if_changed(&mut out.output_latency_ms, live.and_then(output_latency_ms));
            changed |= set_if_changed(&mut out.actual_sample_rate_hz,
                live.map(|p| p.actual_sample_rate).filter(|hz| *hz > 0));
            changed |= set_if_changed(&mut out.source_sample_rate_hz,
                live.map(|p| p.source_sample_rate).filter(|hz| *hz > 0));
            changed |= set_if_changed(&mut out.actual_buffer_frames, live
                .map(|p| p.output_info.buffer_size_frames.max(p.buffer_size_frames))
                .filter(|frames| *frames > 0).map(|frames| frames as u32));
            if changed {
                cx.notify();
            }
        }

        // Auto-cancel active A/B audition if track changes or stopped.
        if let (Some(last), Some(info)) = (&self.dsp_domain.last_audition_source, &info)
            && info.source.trim() != last
        {
            self.dsp_domain.last_audition_source = None;
            let _ = stack.audition.end(false);
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.audition.active = false;
                g.dsp_workspace.audition.busy = false;
                g.dsp_workspace.audition.status_label = "曲目已切换，等响度对比已自动退出".into();
            }
            cx.notify();
        }

        self.poll_vst3_editors(&stack.vst3);
        if want_audition_check {
            let native_rack = self.dsp_draft.is_none()
                .then(|| stack.dsp.try_rack_state())
                .flatten();
            let rack_state = self.dsp_draft.as_ref()
                .map(|draft| &draft.next)
                .or(native_rack.as_ref());
            let unsupported = if let Some(ref pinfo) = info {
                if pinfo.state == tae::types::PlaybackState::Stopped {
                    Some("请先开始播放本地 PCM 曲目".to_string())
                } else if let Some(rack_state) = rack_state {
                    tae::dsp::validate_audition_preflight(
                        &pinfo.source,
                        Some(pinfo),
                        &rack_state.processing,
                        &rack_state.graph,
                    )
                    .err()
                } else {
                    return;
                }
            } else {
                Some("当前没有活动播放会话".to_string())
            };
            if let Ok(mut g) = self.shared.lock()
                && set_if_changed(&mut g.dsp_workspace.audition.unsupported_reason, unsupported)
            {
                cx.notify();
            }
        }
    }

    fn dsp_draft_revision(&self) -> DraftRevision {
        match self.dsp_draft.as_ref() {
            None => DraftRevision::Unloaded,
            Some(draft) if draft.dirty() => DraftRevision::Dirty,
            Some(draft) => DraftRevision::Clean(draft.ack.revision),
        }
    }

    fn poll_dsp_presentation(
        &mut self,
        rt: &Arc<TwilightRuntime>,
        stack: &twilight_core::playback::NativeAudioStack,
        visible: bool,
        spectrum: Option<SpectrumDemand>,
        cx: &mut Context<Self>,
    ) {
        let generation = stack.engine.generation();
        let sample = self.dsp_domain.poll.as_mut()
            .and_then(dsp_presentation::DspPoll::take_sample);
        if let Some(sample) = sample {
            self.dsp_domain.lease_active = sample.lease_active;
            if visible
                && sample.request.engine_generation == generation
                && !rt.app().playback().audio_recovery_state().busy()
                && self.apply_dsp_sample(sample, spectrum)
            {
                cx.notify();
            }
        }

        if !visible {
            self.dsp_domain.last_status_poll = None;
            self.dsp_domain.last_vis_poll = None;
        }
        let now = Instant::now();
        let capture = spectrum.is_some_and(|demand| !demand.paused && demand.tab != AudioWorkspaceTab::Output)
            && self.dsp_domain.last_vis_poll
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(45));
        // Pausing FFT freezes the trace but still follows device and rack changes.
        let graph_status = visible
            && (capture || self.dsp_domain.last_status_poll
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(150)));
        let update_lease = spectrum.is_some() != self.dsp_domain.lease_active;
        if !capture && !graph_status && !update_lease {
            return;
        }
        let request = dsp_presentation::Request {
            engine_generation: generation,
            spectrum,
            capture,
            graph_status,
            draft: if graph_status { self.dsp_draft_revision() } else { DraftRevision::Dirty },
        };
        let poll = self.dsp_domain.poll
            .get_or_insert_with(|| dsp_presentation::start(rt.clone(), cx));
        if poll.request(request) {
            if capture {
                self.dsp_domain.last_vis_poll = Some(now);
            }
            if graph_status {
                self.dsp_domain.last_status_poll = Some(now);
            }
        }
    }

    fn apply_dsp_sample(
        &mut self,
        sample: dsp_presentation::Sample,
        spectrum: Option<SpectrumDemand>,
    ) -> bool {
        let dsp_presentation::Sample { request, spectrum: data, graph, rack, .. } = sample;
        let mut changed = false;
        let graph = match rack {
            Some((state, ack))
                if request.draft == self.dsp_draft_revision()
                    && graph.as_ref().is_none_or(|graph| ack.revision >= graph.revision) =>
            {
                let status = graph.filter(|graph| graph.revision == ack.revision)
                    .unwrap_or_else(|| ack.clone());
                self.load_confirmed_rack(state, ack);
                changed = true;
                Some(status)
            }
            _ => graph,
        };
        let accept_spectrum = request.capture && request.spectrum == spectrum;
        let Ok(mut g) = self.shared.lock() else {
            return changed;
        };
        let m = &mut g.dsp_workspace;
        let ov = &mut m.overview;
        if accept_spectrum && let Some(data) = data {
            changed |= data.active || !ov.spectrum_db.is_empty();
            accept_spectrum_sample(&mut self.dsp_domain, ov, &data);
            changed |= set_if_changed(&mut ov.peak_db, (data.active && data.peak_db.is_finite()).then_some(data.peak_db));
            changed |= set_if_changed(&mut ov.rms_db, (data.active && data.rms_db.is_finite()).then_some(data.rms_db));
        }
        let Some(gs) = graph.filter(|status| m.ack_revision.is_none_or(|ack| status.revision >= ack))
        else {
            return changed;
        };
        changed |= set_if_changed(&mut m.ack_revision, Some(gs.revision));
        for node in &mut m.nodes {
            if let Some(status) = gs.nodes.iter().find(|s| s.id == node.id) {
                changed |= set_if_changed(&mut node.active, status.active);
                if node.bypass_reason != status.bypass_reason {
                    node.bypass_reason.clone_from(&status.bypass_reason);
                    changed = true;
                }
                changed |= set_if_changed(&mut node.latency_frames, status.latency_frames as u32);
            }
        }
        changed |= update_meter(m, gs.meter);
        let ov = &mut m.overview;
        changed |= set_if_changed(&mut ov.process_ms,
            gs.average_process_ms.filter(|ms| ms.is_finite() && *ms > 0.));
        let timing = |node: &tae::types::DspNodeStatus| {
            (node.process_calls > 0 && node.average_process_ms.is_finite())
                .then_some(node.average_process_ms)
        };
        if gs.nodes.len() != ov.node_timings.len()
            || gs.nodes.iter().zip(&ov.node_timings).any(|(node, (id, time, active))| {
                node.id != *id || timing(node) != *time || node.active != *active
            })
        {
            ov.node_timings.clear();
            ov.node_timings.extend(gs.nodes.into_iter().map(|node| {
                let ms = timing(&node);
                (node.id, ms, node.active)
            }));
            changed = true;
        }
        changed |= set_if_changed(&mut ov.latency_ms, (gs.latency_sample_rate > 0).then(|| {
            gs.total_latency_frames as f64 / gs.latency_sample_rate as f64 * 1000.0
        }));
        changed
    }

    fn poll_vst3_editors(&mut self, vst3: &tae::Vst3CatalogService) {
        if self.dsp_domain.vst3_editors.is_empty() {
            return;
        }
        let catalog = vst3.list_entries();
        let mut closed_nodes = Vec::new();
        let mut resize_events = Vec::new();
        let mut want_audio_flush = false;

        let keys: Vec<String> = self.dsp_domain.vst3_editors.keys().cloned().collect();
        for node_id in keys {
            let Some(slot) = self.dsp_domain.vst3_editors.get_mut(&node_id) else {
                continue;
            };
            if !slot.session.is_alive() {
                if let Some(err) = slot.session.last_error()
                    && let Ok(mut g) = self.shared.lock()
                {
                    g.dsp_workspace.status_message = format!("VST3 插件界面已关闭：{err}");
                }
                closed_nodes.push(node_id);
                continue;
            }
            if let Some((w, h)) = slot.session.take_resize_request() {
                resize_events.push((node_id.clone(), w, h));
            }
            let edits = slot.session.drain_parameter_edits();
            if !edits.is_empty() {
                let mut changed_params: Vec<(u32, f64)> = Vec::new();
                if let Some(d) = self.dsp_draft.as_mut()
                    && let Some(node) = d.next.graph.nodes.iter_mut().find(|n| n.id == node_id)
                {
                    for edit in &edits {
                        let current_val = node
                            .params
                            .get("parameters")
                            .and_then(|v| v.as_object())
                            .and_then(|m| m.get(&edit.param_id.to_string()))
                            .and_then(|v| v.as_f64());
                        let suppressed_echo =
                            current_val.is_some_and(|cur| (cur - edit.value).abs() < 1e-6);
                        if !suppressed_echo
                            && apply_vst3_param_to_node(node, edit.param_id, edit.value, &catalog)
                                .is_ok()
                        {
                            changed_params.push((edit.param_id, edit.value.clamp(0.0, 1.0)));
                        }
                        if edit.editing {
                            slot.editing_active = true;
                            if slot.pending_audio_sync_at.is_none() {
                                slot.pending_audio_sync_at = Some(Instant::now());
                            }
                        } else {
                            slot.editing_active = false;
                            slot.pending_audio_sync_at = None;
                            want_audio_flush = true;
                        }
                    }
                    if !changed_params.is_empty()
                        && let Ok(mut g) = self.shared.lock()
                    {
                        g.dsp_workspace.dirty = d.dirty();
                        if let Some(view_node) =
                            g.dsp_workspace.nodes.iter_mut().find(|n| n.id == node_id)
                        {
                            for (pid, val) in changed_params {
                                if let Some(p) =
                                    view_node.vst3_params.iter_mut().find(|p| p.id == pid)
                                {
                                    p.normalized_value = val;
                                }
                            }
                        }
                    }
                }
            }
            if slot
                .pending_audio_sync_at
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(180))
            {
                slot.pending_audio_sync_at = None;
                want_audio_flush = true;
            }
        }

        for nid in closed_nodes {
            send_domain(&self.event_queue, Event::Vst3EditorClosed(nid));
        }
        for (nid, width, height) in resize_events {
            send_domain(
                &self.event_queue,
                Event::Vst3EditorPluginResize {
                    node_id: nid,
                    width,
                    height,
                },
            );
        }
        if want_audio_flush {
            send_domain(&self.event_queue, Event::FlushVst3AudioSync);
        }
    }

    pub(super) fn handle_dsp_domain_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::OpraLoaded(res) => {
                self.dsp_domain.opra_loading = false;
                let locale = twilight_ui::ActiveLocaleState::current(cx);
                let status = match res {
                    Ok(catalog) => {
                        let n = catalog.len();
                        self.dsp_domain.opra_catalog = Some(catalog);
                        if n == 0 {
                            twilight_ui::l(locale, "本地暂无补偿方案，请先更新数据库。", "No local profiles. Update the database to get started.").into()
                        } else {
                            let source = if self.dsp_domain.opra_network {
                                twilight_ui::l(locale, "已更新", "Updated")
                            } else {
                                twilight_ui::l(locale, "本地缓存", "Local cache")
                            };
                            if locale.is_en() { format!("{source} · {n} profiles") }
                            else { format!("{source} · {n} 个补偿方案") }
                        }
                    }
                    Err(e) => e,
                };
                self.shared.lock().unwrap_or_else(|e| e.into_inner()).dsp_workspace.opra_status = status;
                self.project_opra_search();
                cx.notify();
            }
            Event::HifiTools(shown,action) => self.handle_hifi_tools_action(&shown,action,cx),
            Event::Undo => self.undo_rack(cx),
            Event::Redo => self.redo_rack(cx),
            Event::SelectScene(scene_id) => self.select_dsp_scene(&scene_id, cx),
            Event::SceneOp(op) => self.handle_scene_op(op, cx),
            Event::NodeParam(id, key, val) => {
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let node = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == id)
                        .ok_or("处理器已不在当前草稿中")?;
                    node.params.insert(key.clone(), val.clone());
                    if node.node_type == tae::types::DspNodeType::Crossfeed && key == "algorithm" {
                        if let Some(s) = val.as_str() {
                            node.params.insert("algorithm".into(), s.into());
                            next.processing.crossfeed_algorithm = s.to_string();
                        }
                    } else if node.node_type == tae::types::DspNodeType::ReplayGain {
                        if key == "clip" && let Some(b) = val.as_bool() {
                            next.processing.replay_gain_clip = b;
                        }
                    }
                    Ok(None)
                });
            }
            Event::ResetNodeParams(id) => {
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let node = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == id)
                        .ok_or("处理器已不在当前草稿中")?;
                    node.params = super::dsp_rack_controller::node_factory_params(node.node_type);
                    Ok(None)
                });
            }
            Event::UpdateConvolver(id, conv) => {
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let node = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == id)
                        .ok_or("未找到卷积节点")?;
                    node.params.insert("wet".into(), conv.wet.clamp(0.0, 1.0).into());
                    node.params.insert("dry".into(), conv.dry.clamp(0.0, 1.0).into());
                    node.params.insert("gainDb".into(), conv.gain_db.clamp(-24.0, 12.0).into());
                    node.params.insert("delayMs".into(), conv.delay_ms.clamp(0.0, 500.0).into());
                    node.params.insert("polarityInverted".into(), conv.polarity_inverted.into());
                    node.params.insert("partitionSize".into(), conv.partition_size.into());
                    node.params.insert(
                        "routingMode".into(),
                        match conv.routing_mode {
                            ConvolverRoutingMode::Diagonal => "diagonal",
                            ConvolverRoutingMode::MonoToMany => "monoToMany",
                            ConvolverRoutingMode::Matrix => "matrix",
                        }
                        .into(),
                    );
                    node.params.insert("layout".into(), conv.layout.clone().into());
                    node.params.insert("matrix".into(), serde_json::json!(conv.matrix));
                    next.processing.convolver_wet = conv.wet.clamp(0.0, 1.0);
                    next.processing.convolver_dry = conv.dry.clamp(0.0, 1.0);
                    next.processing.convolver_gain_db = conv.gain_db.clamp(-24.0, 12.0);
                    next.processing.convolver_delay_ms = conv.delay_ms.clamp(0.0, 500.0);
                    next.processing.convolver_polarity_inverted = conv.polarity_inverted;
                    Ok(None)
                });
            }
            Event::ImportConvolverIr(node_id) => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择脉冲响应文件 (WAV / FLAC / AIFF)".into()),
                });
                let rt = self.runtime.clone();
                cx.spawn(async move |weak, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first().cloned()
                    {
                        let asset = rt.as_ref().and_then(|r| {
                            r.app()
                                .playback()
                                .import_dsp_asset(tae::DspAssetKind::ImpulseResponse, &path, None)
                                .ok()
                        });
                        let _ = weak.update(cx, |app, cx| {
                            let (asset_id, stored_path) = if let Some(ref rec) = asset {
                                (rec.id.clone(), rec.path.to_string_lossy().into_owned())
                            } else {
                                (String::new(), path.to_string_lossy().into_owned())
                            };
                            let nid = node_id.clone();
                            app.apply_rack_mutation(true, cx, move |next, _m| {
                                let node = next
                                    .graph
                                    .nodes
                                    .iter_mut()
                                    .find(|n| n.id == nid)
                                    .ok_or("未找到卷积节点")?;
                                if !asset_id.is_empty() {
                                    node.params.remove("impulseAssetId");
                                    node.params
                                        .insert("impulseResponseAssetId".into(), asset_id.into());
                                }
                                node.params
                                    .insert("impulseResponsePath".into(), stored_path.clone().into());
                                next.processing.convolver_ir_path = stored_path;
                                Ok(None)
                            });
                            app.refresh_dsp_library_projection();
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Event::UpdateOutputStage(stage) => {
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let o = &mut next.graph.output_stage;
                    o.target_sample_rate_mode =
                        serde_json::from_value(serde_json::json!(stage.target_rate_mode))
                            .unwrap_or_default();
                    o.target_sample_rate = match stage.target_rate_mode {
                        twilight_ui::workspaces::DspOutputTargetRateMode::Fixed => {
                            tae::TargetSampleRate::Hz(stage.fixed_sample_rate_hz)
                        }
                        _ => tae::TargetSampleRate::Device,
                    };
                    o.resampler_quality =
                        serde_json::from_value(serde_json::json!(stage.resampler_quality))
                            .unwrap_or_default();
                    o.resampler_phase =
                        serde_json::from_value(serde_json::json!(stage.resampler_phase))
                            .unwrap_or_default();
                    o.dither =
                        serde_json::from_value(serde_json::json!(stage.dither)).unwrap_or_default();
                    o.headroom_enabled = stage.headroom_enabled;
                    o.headroom_gain_db = stage.headroom_gain_db.clamp(-18.0, 0.0);
                    o.safety_clamp = stage.safety_clamp;
                    next.processing.headroom_enabled = o.headroom_enabled;
                    next.processing.headroom_gain_db = o.headroom_gain_db;
                    Ok(None)
                });
            }
            Event::SetEqBandCount(target_count) => {
                self.apply_rack_mutation(true, cx, move |next, m| {
                    let target_freqs: &[f64] = if target_count >= 32 {
                        DEFAULT_EQ_32_FREQUENCIES
                    } else {
                        DEFAULT_EQ_10_FREQUENCIES
                    };
                    let default_bands = if target_count >= 32 {
                        default_eq_bands_32()
                    } else {
                        default_eq_bands_10()
                    };
                    let prev_bands = &m.eq_bands;
                    let new_bands: Vec<tae::types::EqBand> = target_freqs
                        .iter()
                        .zip(default_bands.iter())
                        .map(|(&freq, def_b)| {
                            let nearest_gain = prev_bands
                                .iter()
                                .min_by(|a, b| {
                                    (a.frequency.ln() - freq.ln())
                                        .abs()
                                        .total_cmp(&(b.frequency.ln() - freq.ln()).abs())
                                })
                                .map(|b| b.gain)
                                .unwrap_or(0.0);
                            tae::types::EqBand {
                                frequency: freq,
                                gain: nearest_gain,
                                q: def_b.q,
                                enabled: true,
                                filter_type: "peak".into(),
                                channel_mask: None,
                            }
                        })
                        .collect();
                    next.processing.eq_bands = new_bands.clone();
                    if let Some(n) = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                    {
                        n.params.insert("bands".into(), serde_json::json!(new_bands));
                    }
                    m.selected_band_idx = 0;
                    Ok(None)
                });
            }
            Event::EqOp(op) => match op {
                DspEqOp::ToggleOpra | DspEqOp::ToggleOpraSearch => {
                    let opened = {
                        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                        let m = &mut s.dsp_workspace;
                        m.opra_search_open = !m.opra_search_open;
                        m.opra_search_open
                    };
                    if opened { self.load_opra(false, cx); }
                    cx.notify();
                },
                DspEqOp::RefreshOpra => self.load_opra(true,cx),
                DspEqOp::DisableOpra => self.apply_headphone(None,cx),
                DspEqOp::ToggleAutoPreamp(enabled) => self.toggle_eq_auto(enabled,cx),
                op @ (DspEqOp::SavePreset(_) | DspEqOp::RenamePreset(_,_) | DspEqOp::DeletePreset(_) | DspEqOp::UpdatePreset(_,_) | DspEqOp::RestoreBuiltinPresets) => self.eq_library_action(op,cx),
                DspEqOp::SetResponseView(_) | DspEqOp::ClearAutoEqCsv => {
                    if let Ok(mut g) = self.shared.lock() {
                        let _ = apply_eq_ui_op(&mut g.dsp_workspace, &op);
                    }
                    cx.notify();
                }
                DspEqOp::ImportAutoEqCsv => {
                    let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("选择 AutoEq 频响 CSV (.csv) 或 APO 校正文件 (.txt / .apo)".into()),
                    });
                    let Some(rt) = self.runtime.clone() else {
                        return;
                    };
                    cx.spawn(async move |weak, cx| {
                        let Ok(Ok(Some(paths))) = picker.await else {
                            return;
                        };
                        let Some(path) = paths.first().cloned() else {
                            return;
                        };
                        let ext = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .unwrap_or_default();
                        if ext == "csv" {
                            let source_name = path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Imported AutoEq CSV")
                                .to_string();
                            let read_res = match std::fs::metadata(&path) {
                                Ok(meta) if meta.len() > tae::MAX_AUTOEQ_CSV_BYTES as u64 => {
                                    Err("AutoEq CSV exceeds the 5 MiB size limit".to_string())
                                }
                                Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string()),
                                Err(e) => Err(e.to_string()),
                            };
                            let _ = weak.update(cx, |app, cx| {
                                if let Ok(mut g) = app.shared.lock() {
                                    match read_res {
                                        Ok(text) => {
                                            let _ = apply_auto_eq_csv_text(
                                                &mut g.dsp_workspace,
                                                &source_name,
                                                &text,
                                            );
                                        }
                                        Err(err) => {
                                            g.dsp_workspace.fr_import_error = Some(err.clone());
                                            g.dsp_workspace.status_message =
                                                format!("导入 AutoEq CSV 失败：{err}");
                                        }
                                    }
                                }
                                cx.notify();
                            });
                            return;
                        }
                        if ext != "txt" && ext != "apo" {
                            let _ = weak.update(cx, |app, cx| {
                                if let Ok(mut g) = app.shared.lock() {
                                    let msg = format!(
                                        "不支持的文件扩展名 `.{ext}`，请选择 .csv / .txt / .apo"
                                    );
                                    g.dsp_workspace.fr_import_error = Some(msg.clone());
                                    g.dsp_workspace.status_message = msg;
                                }
                                cx.notify();
                            });
                            return;
                        }
                        let imported = rt
                            .app()
                            .playback()
                            .import_dsp_asset(tae::DspAssetKind::CorrectionProfile, &path, None)
                            .map_err(|e| e.to_string());
                        let _ = weak.update(cx, |app, cx| {
                            match imported {
                                Ok(rec) => {
                                    if let Ok(mut g) = app.shared.lock() {
                                        g.dsp_workspace.fr_import_error = None;
                                    }
                                    if let Ok(text) = std::fs::read_to_string(&rec.path)
                                        && let Ok(parsed) = tae::parse_correction_profile_text(&text)
                                    {
                                        app.apply_rack_mutation(true, cx, move |next, _| {
                                            next.processing.eq_mode = "parametric".into();
                                            next.processing.eq_preamp = parsed.preamp_db;
                                            next.processing.eq_bands = parsed.bands.clone();
                                            if let Some(n) = next
                                                .graph
                                                .nodes
                                                .iter_mut()
                                                .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                                            {
                                                n.params.insert("mode".into(), "parametric".into());
                                                n.params.insert("preampDb".into(), parsed.preamp_db.into());
                                                n.params.insert("bands".into(), serde_json::json!(parsed.bands));
                                                n.params.insert("correctionAssetId".into(), rec.id.into());
                                            }
                                            Ok(None)
                                        });
                                    }
                                    app.refresh_dsp_library_projection();
                                }
                                Err(err) => {
                                    if let Ok(mut g) = app.shared.lock() {
                                        g.dsp_workspace.fr_import_error = Some(err.clone());
                                        g.dsp_workspace.status_message = format!("导入 AutoEq 失败：{err}");
                                    }
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                DspEqOp::ApplySnapshot(preamp, bands) => {
                    self.apply_rack_mutation(true, cx, move |next, m| {
                        let wire_bands: Vec<tae::types::EqBand> = bands
                            .iter()
                            .map(|b| tae::types::EqBand {
                                frequency: b.frequency,
                                gain: b.gain,
                                q: b.q,
                                enabled: b.enabled,
                                filter_type: b.filter_type.as_str().into(),
                                channel_mask: b.channel_mask,
                            })
                            .collect();
                        next.processing.eq_preamp = preamp;
                        next.processing.eq_bands = wire_bands.clone();
                        if let Some(n) = next
                            .graph
                            .nodes
                            .iter_mut()
                            .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                        {
                            n.params.insert("preampDb".into(), preamp.into());
                            n.params.insert("bands".into(), serde_json::json!(wire_bands));
                        }
                        m.selected_band_idx = 0;
                        Ok(None)
                    });
                }
                DspEqOp::EditBands(bands) => {
                    self.apply_rack_mutation(true, cx, move |next, m| {
                        for (i, band) in bands {
                            super::dsp_rack_controller::edit(next, m, AppEvent::DspUpdateEqBand(i, band))?;
                        }
                        Ok(None)
                    });
                }
                op @ (DspEqOp::AddBand | DspEqOp::AddBandAt(_, _)) => {
                    let (frequency, gain) = if let DspEqOp::AddBandAt(frequency, gain) = op { (frequency.clamp(20., 20000.), gain.clamp(-24., 24.)) } else { (1000., 0.) };
                    self.apply_rack_mutation(true, cx, move |next, m| {
                        if next.processing.eq_bands.len() >= 32 {
                            return Err("EQ 频段数量已达到上限 (32 段)".into());
                        }
                        next.processing.eq_bands.push(tae::types::EqBand {
                            frequency,
                            gain,
                            q: 1.0,
                            enabled: true,
                            filter_type: "peak".into(),
                            channel_mask: None,
                        });
                        let idx = next.processing.eq_bands.len() - 1;
                        if let Some(n) = next
                            .graph
                            .nodes
                            .iter_mut()
                            .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                        {
                            n.params.insert("bands".into(), serde_json::json!(next.processing.eq_bands));
                        }
                        m.selected_band_idx = idx;
                        Ok(None)
                    });
                }
                op @ (DspEqOp::RemoveBand(_) | DspEqOp::RemoveBands(_)) => {
                    let indices = match op { DspEqOp::RemoveBand(i) => vec![i], DspEqOp::RemoveBands(indices) => indices, _ => unreachable!() };
                    self.apply_rack_mutation(true, cx, move |next, m| {
                        if indices.iter().any(|i| *i < next.processing.eq_bands.len()) {
                            let mut i = 0;
                            next.processing.eq_bands.retain(|_| { let keep = !indices.contains(&i); i += 1; keep });
                            if let Some(n) = next
                                .graph
                                .nodes
                                .iter_mut()
                                .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                            {
                                n.params.insert("bands".into(), serde_json::json!(next.processing.eq_bands));
                            }
                            m.selected_band_idx = m
                                .selected_band_idx
                                .min(next.processing.eq_bands.len().saturating_sub(1));
                        }
                        Ok(None)
                    });
                }
            },
            Event::LibraryOp(op) => self.handle_library_op(op, cx),
            Event::Vst3Op(op) => self.handle_vst3_op(op, cx),
            Event::ScanVst3 => self.scan_vst3_plugins(cx),
            Event::ScanVst3Done(res) => {
                self.refresh_dsp_library_projection();
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.status_message = match res {
                        Ok(count) => format!("已完成 VST3 扫描，共发现 {count} 个插件"),
                        Err(e) => e,
                    };
                }
                cx.notify();
            }
            Event::AssignVst3(node_id, catalog_id) => {
                if let Some(rt) = self.runtime.as_ref()
                    && !rt.app().playback().vst3_enabled()
                {
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.status_message =
                            "VST3 插件支持已关闭，请先在资料库启用 VST3".into();
                    }
                    cx.notify();
                    return;
                }
                let entry = self
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.app().playback().native())
                    .and_then(|s| s.vst3.list_entries().into_iter().find(|e| e.class_id == catalog_id));
                let nid_check = node_id.clone();
                let cid_check = catalog_id.clone();
                if self
                    .dsp_domain
                    .vst3_editors
                    .get(&nid_check)
                    .is_some_and(|slot| slot.class_id != cid_check)
                {
                    self.close_vst3_editor(&nid_check, cx);
                }
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let node = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node_id)
                        .ok_or("未找到 VST3 节点")?;
                    apply_assign_vst3_to_node(node, &catalog_id, entry.as_ref())?;
                    Ok(None)
                });
                self.reconcile_vst3_editors_against_draft(cx);
            }
            Event::SetVst3Param(node_id, param_id, norm_val) => {
                let catalog = self
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.app().playback().native())
                    .map(|s| s.vst3.list_entries())
                    .unwrap_or_default();
                let prev_val = self.dsp_draft.as_ref().and_then(|d| {
                    d.next
                        .graph
                        .nodes
                        .iter()
                        .find(|n| n.id == node_id)
                        .and_then(|n| n.params.get("parameters"))
                        .and_then(|v| v.as_object())
                        .and_then(|m| m.get(&param_id.to_string()))
                        .and_then(|v| v.as_f64())
                });
                let clamped = norm_val.clamp(0.0, 1.0);
                let nid_editor = node_id.clone();
                self.apply_rack_mutation(true, cx, move |next, _m| {
                    let node = next
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node_id)
                        .ok_or("未找到 VST3 节点")?;
                    apply_vst3_param_to_node(node, param_id, clamped, &catalog)?;
                    Ok(None)
                });
                let changed = prev_val.is_none_or(|cur| (cur - clamped).abs() >= 1e-6);
                if changed && let Some(slot) = self.dsp_domain.vst3_editors.get(&nid_editor) {
                    let _ = slot.session.set_parameter(param_id, clamped);
                }
            }
            Event::SetVst3Page(page) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.vst3_param_page = page;
                }
                cx.notify();
            }
            Event::TedspOp(op) => self.handle_tedsp_op(op, cx),
            Event::AuditionToggle(on) => {
                if on {
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.open_dropdown = Some("audition-panel".into());
                    }
                    self.handle_audition_op(DspAuditionOp::MeasureAndMatch, cx);
                } else {
                    if let Some(rt) = &self.runtime
                        && let Some(stack) = rt.app().playback().native()
                    {
                        let _ = stack.audition.end(false);
                        self.reload_rack(cx);
                    }
                    self.dsp_domain.last_audition_source = None;
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.audition.active = false;
                        g.dsp_workspace.audition.busy = false;
                        g.dsp_workspace.audition.status_label = "未启用等响度对比".into();
                    }
                    cx.notify();
                }
            }
            Event::AuditionBranch(branch) => {
                if let Some(rt) = &self.runtime
                    && let Some(stack) = rt.app().playback().native()
                {
                    let native_branch = match branch {
                        AuditionBranchView::RawA => tae::AuditionBranch::A,
                        AuditionBranchView::ProcessedB => tae::AuditionBranch::B,
                    };
                    match stack.audition.select(native_branch) {
                        Ok(status) => {
                            if let Ok(mut g) = self.shared.lock() {
                                g.dsp_workspace.audition.branch = match status.branch {
                                    tae::AuditionBranch::A => AuditionBranchView::RawA,
                                    tae::AuditionBranch::B => AuditionBranchView::ProcessedB,
                                };
                                g.dsp_workspace.audition.status_label =
                                    if status.branch == tae::AuditionBranch::A {
                                        "当前试听：A (原始直通)".into()
                                    } else {
                                        format!(
                                            "当前试听：B (处理链 {:+.2} dB)",
                                            status.compensation_gain_db
                                        )
                                    };
                            }
                        }
                        Err(err) => {
                            if let Ok(mut g) = self.shared.lock() {
                                let msg = if !g.dsp_workspace.audition.active {
                                    "请先开启 A → B 等响度试听后再切换分支".to_string()
                                } else {
                                    format!("切换试听分支失败：{err}")
                                };
                                g.dsp_workspace.status_message = msg;
                            }
                        }
                    }
                }
                cx.notify();
            }
            Event::AuditionOp(op) => self.handle_audition_op(op, cx),
            Event::AuditionFinished(res) => {
                if let Ok(mut g) = self.shared.lock() {
                    let aud = &mut g.dsp_workspace.audition;
                    aud.busy = false;
                    match res {
                        Ok(st) => {
                            aud.active = st.active;
                            aud.branch = match st.branch {
                                tae::AuditionBranch::A => AuditionBranchView::RawA,
                                tae::AuditionBranch::B => AuditionBranchView::ProcessedB,
                            };
                            aud.branch_a_lufs = Some(st.reference_lufs);
                            aud.branch_b_lufs = Some(st.wet_lufs);
                            aud.branch_a_true_peak_db = Some(st.reference_true_peak_db);
                            aud.branch_b_true_peak_db = Some(st.wet_true_peak_db);
                            aud.compensation_gain_db = st.compensation_gain_db;
                            aud.match_offset_db = st.residual_error_lu;
                            aud.snapshot_a_label = format!("{:.2} LUFS", st.reference_lufs);
                            aud.status_label = if st.calibrated {
                                format!("等响度已匹配 (±{:.2} LU)", st.residual_error_lu)
                            } else {
                                format!("已启动对比 (误差 {:.2} LU)", st.residual_error_lu)
                            };
                        }
                        Err(e) => {
                            aud.active = false;
                            aud.status_label = format!("对比校准失败：{e}");
                        }
                    }
                }
                cx.notify();
            }
            Event::OverviewOp(op) => {
                if let Ok(mut g) = self.shared.lock() {
                    apply_overview_op(&mut self.dsp_domain, &mut g.dsp_workspace.overview, op);
                }
                cx.notify();
            }
            Event::SetBufferDraft(frames) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.requested_buffer_frames = frames;
                    g.dsp_workspace.open_dropdown = None;
                }
                cx.notify();
            }
            Event::ApplyBuffer(frames) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = tokio::task::spawn_blocking(move || {
                        rt.app()
                            .playback()
                            .edit_output_parameter(
                                rt.app().settings(),
                                twilight_core::playback::OutputChange::BufferFrames(frames),
                            )
                            .map(|_| frames)
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|x| x);
                    send_domain(&queue, Event::BufferApplied(res));
                })
                .detach();
            }
            Event::BufferApplied(res) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.status_message = match res {
                        Ok(f) => format!("设备缓冲已更新为 {} 帧", if f == 0 { "自动".to_string() } else { f.to_string() }),
                        Err(e) => e,
                    };
                }
                cx.notify();
            }
            Event::OpenDetachedWindow {
                main_window,
                main_hwnd,
                display_id,
            } => self.open_or_focus_detached_window(main_window, main_hwnd, display_id, cx),
            Event::FocusDetachedWindow => self.focus_detached_window(cx),
            Event::DockDetachedWindow => self.dock_detached_window(cx),
            Event::DetachedWindowClosed => self.on_detached_window_closed(cx),
            Event::OpenVst3Editor {
                node_id,
                display_id,
                scale_factor,
            } => self.open_or_focus_vst3_editor(&node_id, display_id, scale_factor, cx),
            Event::CloseVst3Editor(node_id) | Event::Vst3EditorClosed(node_id) => {
                self.close_vst3_editor(&node_id, cx);
            }
            Event::Vst3EditorResized {
                node_id,
                width,
                height,
            } => {
                if let Some(slot) = self.dsp_domain.vst3_editors.get(&node_id) {
                    let _ = slot.session.notify_host_resized(width, height);
                }
            }
            Event::Vst3EditorPluginResize {
                node_id,
                width,
                height,
            } => {
                if let Some(slot) = self.dsp_domain.vst3_editors.get(&node_id) {
                    let _ = slot.window.update(cx, |editor, win, cx| {
                        editor.resize_host_for_plugin(win, width, height);
                        cx.notify();
                    });
                }
            }
            Event::FlushVst3AudioSync => {
                self.save_rack(cx);
                self.sync_vst3_editor_open_flags();
            }
        }
    }

    pub(super) fn open_or_focus_detached_window(
        &mut self,
        main_window: Option<gpui::AnyWindowHandle>,
        main_hwnd: Option<isize>,
        display_id: Option<gpui::DisplayId>,
        cx: &mut Context<Self>,
    ) {
        if let Some(mw) = main_window {
            self.dsp_domain.main_window = Some(mw);
        }
        if let Some(mh) = main_hwnd {
            self.dsp_domain.main_hwnd = Some(mh);
        }
        if let Ok(mut g) = self.shared.lock()
            && g.dsp_workspace.open_dropdown.as_deref() == Some("signal-path")
        {
            g.dsp_workspace.open_dropdown = None;
        }

        let hidden_for_tests = cx
            .try_global::<dsp_editor_window::HiddenDetachedDspWindow>()
            .is_some();

        if let Some(handle) = self.dsp_domain.detached_window {
            let focused = handle
                .update(cx, |_, window, _| {
                    if !hidden_for_tests {
                        twilight_windows::auxiliary::dsp_editor::restore_and_activate_window(
                            window,
                        );
                    }
                })
                .is_ok();
            if focused {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.detached_window_open = true;
                }
                cx.notify();
                return;
            }
            self.dsp_domain.detached_window = None;
            self.dsp_domain.detached_hwnd = None;
            self.dsp_domain
                .detached_alive
                .store(false, std::sync::atomic::Ordering::Release);
        }

        if self.dsp_draft.is_none() && self.runtime.is_some() {
            self.reload_rack_on_entry(cx);
        } else if let Some(rt) = &self.runtime
            && let Some(stack) = rt.app().playback().native()
            && self.dsp_draft.as_ref().is_some_and(|d| !d.dirty())
            && let Ok(gs) = stack.engine.dsp_graph_status()
            && self
                .dsp_draft
                .as_ref()
                .is_some_and(|d| d.ack.revision != gs.revision)
        {
            self.reload_rack_on_entry(cx);
        }

        let displays = cx.displays();
        let display = display_id
            .or(self.main_display)
            .and_then(|id| displays.iter().find(|d| d.id() == id).cloned())
            .or_else(|| cx.primary_display());
        let (work_area, resolved_display_id) = if let Some(d) = display {
            let area = d.visible_bounds();
            (
                twilight_windows::LogicalRect::new(
                    area.left().as_f32().round() as i32,
                    area.top().as_f32().round() as i32,
                    area.size.width.as_f32().round() as i32,
                    area.size.height.as_f32().round() as i32,
                ),
                Some(d.id()),
            )
        } else {
            (
                twilight_windows::LogicalRect::new(0, 0, 1280, 800),
                display_id.or(self.main_display),
            )
        };

        let mut opts = twilight_windows::auxiliary::dsp_editor::detached_dsp_window_options_with_display(
            work_area,
            resolved_display_id,
        );
        if hidden_for_tests {
            opts.show = false;
            opts.focus = false;
        }

        self.dsp_domain
            .detached_teardown
            .store(false, std::sync::atomic::Ordering::Release);
        self.dsp_domain
            .detached_alive
            .store(true, std::sync::atomic::Ordering::Release);

        let main_app = cx.entity();
        let shared = self.shared.clone();
        let eq = self.event_queue.clone();
        let alive = self.dsp_domain.detached_alive.clone();
        let teardown = self.dsp_domain.detached_teardown.clone();
        let hwnd_slot = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let hwnd_slot_open = hwnd_slot.clone();

        match cx.open_window_sync(opts, move |window, cx| {
            window.set_window_title(twilight_windows::auxiliary::DSP_EDITOR_TITLE);
            if let Some(raw) = twilight_windows::auxiliary::dsp_editor::extract_hwnd_raw(window) {
                hwnd_slot_open.store(raw, std::sync::atomic::Ordering::Release);
            }
            let eq_close = eq.clone();
            let alive_close = alive.clone();
            let teardown_close = teardown.clone();
            window.on_window_should_close(cx, move |_, _| {
                alive_close.store(false, std::sync::atomic::Ordering::Release);
                if !teardown_close.load(std::sync::atomic::Ordering::Acquire) {
                    send_domain(&eq_close, Event::DetachedWindowClosed);
                }
                true
            });
            cx.new(|cx| {
                dsp_editor_window::DetachedDspWindow::new(
                    main_app,
                    shared,
                    eq,
                    alive,
                    teardown,
                    window,
                    cx,
                )
            })
        }) {
            Ok(handle) => {
                let raw = hwnd_slot.load(std::sync::atomic::Ordering::Acquire);
                self.dsp_domain.detached_window = Some(handle);
                self.dsp_domain.detached_hwnd = (raw != 0).then_some(raw);
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.detached_window_open = true;
                }
            }
            Err(err) => {
                self.dsp_domain
                    .detached_alive
                    .store(false, std::sync::atomic::Ordering::Release);
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.detached_window_open = false;
                    g.dsp_workspace.status_message = format!("无法打开独立 DSP 窗口：{err}");
                }
            }
        }
        cx.notify();
    }

    pub(super) fn focus_detached_window(&mut self, cx: &mut Context<Self>) {
        let hidden_for_tests = cx
            .try_global::<dsp_editor_window::HiddenDetachedDspWindow>()
            .is_some();
        if let Some(handle) = self.dsp_domain.detached_window
            && handle
                .update(cx, |_, window, _| {
                    if !hidden_for_tests {
                        twilight_windows::auxiliary::dsp_editor::restore_and_activate_window(
                            window,
                        );
                    }
                })
                .is_ok()
        {
            return;
        }
        self.on_detached_window_closed(cx);
    }

    pub(super) fn dock_detached_window(&mut self, cx: &mut Context<Self>) {
        self.dsp_domain
            .detached_teardown
            .store(true, std::sync::atomic::Ordering::Release);
        self.dsp_domain
            .detached_alive
            .store(false, std::sync::atomic::Ordering::Release);
        self.dsp_domain.detached_hwnd = None;
        if let Some(handle) = self.dsp_domain.detached_window.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
        if let Ok(mut g) = self.shared.lock() {
            g.dsp_workspace.detached_window_open = false;
        }
        if cx
            .try_global::<dsp_editor_window::HiddenDetachedDspWindow>()
            .is_none()
            && let Some(main) = self.dsp_domain.main_window
        {
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, win, _| {
                    twilight_windows::auxiliary::dsp_editor::restore_and_activate_window(win);
                });
            });
        }
        cx.notify();
    }

    pub(super) fn on_detached_window_closed(&mut self, cx: &mut Context<Self>) {
        self.dsp_domain
            .detached_alive
            .store(false, std::sync::atomic::Ordering::Release);
        self.dsp_domain.detached_window = None;
        self.dsp_domain.detached_hwnd = None;
        if let Ok(mut g) = self.shared.lock() {
            g.dsp_workspace.detached_window_open = false;
        }
        if !self
            .dsp_domain
            .detached_teardown
            .load(std::sync::atomic::Ordering::Acquire)
            && cx
                .try_global::<dsp_editor_window::HiddenDetachedDspWindow>()
                .is_none()
            && let Some(main) = self.dsp_domain.main_window
        {
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, win, _| {
                    twilight_windows::auxiliary::dsp_editor::restore_and_activate_window(win);
                });
            });
        }
        cx.notify();
    }

    pub(super) fn sync_vst3_editor_open_flags(&mut self) {
        if let Ok(mut g) = self.shared.lock() {
            for node in &mut g.dsp_workspace.nodes {
                node.vst3_editor_open = self.dsp_domain.vst3_editors.contains_key(&node.id);
            }
        }
    }

    pub(super) fn close_vst3_editor(&mut self, node_id: &str, cx: &mut Context<Self>) {
        if let Some(mut slot) = self.dsp_domain.vst3_editors.remove(node_id) {
            slot.teardown
                .store(true, std::sync::atomic::Ordering::Release);
            let _ = slot.window.update(cx, |_, win, _| win.remove_window());
            if let Some(raw) = slot.hwnd_raw.take() {
                twilight_windows::auxiliary::dsp_editor::post_close_hwnd_raw(raw);
            }
            slot.session.close();
            self.sync_vst3_editor_open_flags();
            cx.notify();
        }
    }

    pub(super) fn close_all_vst3_editors(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.dsp_domain.vst3_editors.keys().cloned().collect();
        for nid in keys {
            self.close_vst3_editor(&nid, cx);
        }
    }

    pub(super) fn reconcile_vst3_editors_against_draft(&mut self, cx: &mut Context<Self>) {
        if self.dsp_domain.vst3_editors.is_empty() {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.close_all_vst3_editors(cx);
            return;
        };
        let pb = rt.app().playback();
        if !pb.vst3_enabled() {
            self.close_all_vst3_editors(cx);
            return;
        }
        let Some(stack) = pb.native() else {
            self.close_all_vst3_editors(cx);
            return;
        };
        let graph_nodes = self
            .dsp_draft
            .as_ref()
            .map(|d| d.next.graph.nodes.clone())
            .unwrap_or_else(|| stack.dsp.graph().nodes);
        let mut to_close = Vec::new();
        for (node_id, slot) in &self.dsp_domain.vst3_editors {
            let keep = (|| {
                if !slot.session.is_alive() {
                    return None;
                }
                let node = graph_nodes.iter().find(|n| {
                    &n.id == node_id && n.node_type == tae::types::DspNodeType::Vst3Plugin
                })?;
                if node.bypassed {
                    return None;
                }
                let class_id = node
                    .params
                    .get("vst3ClassId")
                    .or_else(|| node.params.get("vst3CatalogId"))
                    .or_else(|| node.params.get("classId"))
                    .or_else(|| node.params.get("catalogId"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if class_id != slot.class_id {
                    return None;
                }
                let entry = stack
                    .vst3
                    .resolve_available_module(&slot.module_path, &slot.class_id)
                    .ok()?;
                if !stack.vst3.is_plugin_enabled(&entry.class_id, &entry.sha256) {
                    return None;
                }
                Some(())
            })()
            .is_some();
            if !keep {
                to_close.push(node_id.clone());
            }
        }
        for node_id in to_close {
            self.close_vst3_editor(&node_id, cx);
        }
        self.sync_vst3_editor_open_flags();
    }

    pub(super) fn open_or_focus_vst3_editor(
        &mut self,
        node_id: &str,
        display_id: Option<gpui::DisplayId>,
        scale_factor: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let hidden_for_tests = cx
            .try_global::<dsp_editor_window::HiddenDetachedDspWindow>()
            .is_some();

        if let Some(existing) = self.dsp_domain.vst3_editors.get(node_id) {
            if existing.session.is_alive()
                && existing
                    .window
                    .update(cx, |_, window, _| {
                        if !hidden_for_tests {
                            twilight_windows::auxiliary::dsp_editor::restore_and_activate_window(
                                window,
                            );
                        }
                    })
                    .is_ok()
            {
                self.sync_vst3_editor_open_flags();
                cx.notify();
                return;
            }
            self.close_vst3_editor(node_id, cx);
        }

        if self.dsp_draft.is_none() && self.runtime.is_some() {
            self.reload_rack(cx);
        }

        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let pb = rt.app().playback();
        let set_err = |msg: String| {
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.status_message = msg;
            }
        };
        if !pb.vst3_enabled() {
            set_err("VST3 插件支持已关闭，无法打开原生界面".into());
            cx.notify();
            return;
        }
        let Some(stack) = pb.native() else {
            set_err("音频引擎不可用，无法打开 VST3 插件界面".into());
            cx.notify();
            return;
        };

        let node = self
            .dsp_draft
            .as_ref()
            .and_then(|d| d.next.graph.nodes.iter().find(|n| n.id == node_id).cloned())
            .or_else(|| stack.dsp.graph().nodes.into_iter().find(|n| n.id == node_id));
        let Some(node) = node.filter(|n| n.node_type == tae::types::DspNodeType::Vst3Plugin)
        else {
            set_err("未找到对应的 VST3 插件节点".into());
            cx.notify();
            return;
        };
        if node.bypassed {
            set_err("该 VST3 插件节点当前处于旁路状态，无法打开界面".into());
            cx.notify();
            return;
        }

        let vst3_extra = node.extra.get("vst3").and_then(|v| v.as_object());
        let class_id = node
            .params
            .get("vst3ClassId")
            .or_else(|| node.params.get("vst3CatalogId"))
            .or_else(|| node.params.get("classId"))
            .or_else(|| node.params.get("catalogId"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                vst3_extra
                    .and_then(|o| o.get("classId"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("")
            .trim()
            .to_string();
        let module_path_str = node
            .params
            .get("vst3ModulePath")
            .and_then(|v| v.as_str())
            .or_else(|| {
                vst3_extra
                    .and_then(|o| o.get("modulePath"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("")
            .trim()
            .to_string();
        if class_id.is_empty() || module_path_str.is_empty() {
            set_err("请先选择并分配一个有效的 VST3 插件".into());
            cx.notify();
            return;
        }

        let module_path = std::path::PathBuf::from(&module_path_str);
        let entry = match stack.vst3.resolve_available_module(&module_path, &class_id) {
            Ok(e) => e,
            Err(err) => {
                set_err(format!("VST3 插件不可用：{err}"));
                cx.notify();
                return;
            }
        };
        if !stack.vst3.is_plugin_enabled(&entry.class_id, &entry.sha256) {
            set_err("该 VST3 插件已被禁用，无法打开界面".into());
            cx.notify();
            return;
        }

        let catalog_has_editor = stack
            .vst3
            .list_entries()
            .into_iter()
            .any(|e| e.class_id == class_id && e.has_editor);
        let extra_has_editor = vst3_extra
            .and_then(|o| o.get("hasEditor").or_else(|| o.get("has_editor")))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !entry.has_editor && !catalog_has_editor && !extra_has_editor {
            set_err("该 VST3 插件未提供原生 GUI 编辑器".into());
            cx.notify();
            return;
        }

        let plugin_name = if !entry.name.trim().is_empty() {
            entry.name.clone()
        } else {
            vst3_extra
                .and_then(|o| o.get("name"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&class_id)
                .to_string()
        };

        let parameters_json = node
            .params
            .get("parameters")
            .and_then(|v| v.as_object())
            .and_then(|obj| serde_json::to_string(obj).ok());
        let state_path = node
            .params
            .get("vst3StatePath")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);
        let state_format = node
            .params
            .get("vst3StateFormat")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let sample_rate = stack
            .engine
            .playback_info()
            .ok()
            .map(|p| p.actual_sample_rate)
            .filter(|&sr| sr > 0)
            .unwrap_or(48_000);

        let req = tae::Vst3EditorOpenRequest {
            module_path: entry.module_path.clone(),
            class_id: entry.class_id.clone(),
            node_id: node_id.to_string(),
            sample_rate,
            channels: 2,
            parameters_json,
            state_path,
            state_format,
            parent_hwnd: None,
        };
        let mut session = match stack.vst3.open_editor_session(req) {
            Ok(s) => s,
            Err(err) => {
                set_err(format!("启动 VST3 插件界面失败：{err}"));
                cx.notify();
                return;
            }
        };

        let child_hwnd_raw = session.child_hwnd_raw();
        let size_phys = session.initial_size_physical();
        let can_resize = session.can_resize();

        let displays = cx.displays();
        let display = display_id
            .or(self.main_display)
            .and_then(|id| displays.iter().find(|d| d.id() == id).cloned())
            .or_else(|| cx.primary_display());
        let (work_area, resolved_display_id) = if let Some(d) = display {
            let area = d.visible_bounds();
            (
                twilight_windows::LogicalRect::new(
                    area.left().as_f32().round() as i32,
                    area.top().as_f32().round() as i32,
                    area.size.width.as_f32().round() as i32,
                    area.size.height.as_f32().round() as i32,
                ),
                Some(d.id()),
            )
        } else {
            (
                twilight_windows::LogicalRect::new(0, 0, 1280, 800),
                display_id.or(self.main_display),
            )
        };
        let scale = scale_factor.unwrap_or(1.0).max(0.5);
        let window_title = format!("{plugin_name} · VST3");
        let mut opts = twilight_windows::auxiliary::dsp_editor_window_options_for_plugin(
            work_area,
            resolved_display_id,
            scale,
            size_phys,
            can_resize,
            Some(&window_title),
        );
        if hidden_for_tests {
            opts.show = false;
            opts.focus = false;
        }

        let main_app = cx.entity();
        let eq = self.event_queue.clone();
        let teardown = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hwnd_slot = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let hwnd_slot_open = hwnd_slot.clone();
        let teardown_close = teardown.clone();
        let teardown_view_close = teardown.clone();
        let teardown_rel = teardown.clone();
        let nid_win = node_id.to_string();
        let nid_view_close = node_id.to_string();
        let nid_resize = node_id.to_string();
        let eq_win_close = eq.clone();
        let eq_view_close = eq.clone();
        let eq_resize = eq.clone();
        let cid_info = class_id.clone();
        let pname_info = plugin_name.clone();
        let title_for_win = window_title.clone();

        let opened = cx.open_window_sync(opts, move |window, cx| {
            window.set_window_title(&title_for_win);
            if let Some(raw) = twilight_windows::auxiliary::dsp_editor::extract_hwnd_raw(window) {
                hwnd_slot_open.store(raw, std::sync::atomic::Ordering::Release);
            }
            window.on_window_should_close(cx, move |_, _| {
                if !teardown_close.load(std::sync::atomic::Ordering::Acquire) {
                    send_domain(&eq_win_close, Event::Vst3EditorClosed(nid_win.clone()));
                }
                true
            });
            cx.new(|cx| {
                let mut editor = twilight_windows::auxiliary::DspEditorWindow::new(
                    work_area,
                    Some(twilight_windows::auxiliary::AttachedDspPluginInfo {
                        plugin_id: cid_info,
                        plugin_name: pname_info,
                        node_id: nid_view_close.clone(),
                        child_hwnd_raw,
                        preferred_width: size_phys.map(|(w, _)| w),
                        preferred_height: size_phys.map(|(_, h)| h),
                        can_resize,
                        error_message: None,
                    }),
                );
                editor.on_resize = Some(Arc::new(move |w, h| {
                    send_domain(
                        &eq_resize,
                        Event::Vst3EditorResized {
                            node_id: nid_resize.clone(),
                            width: w,
                            height: h,
                        },
                    );
                }));
                editor.on_close = Some(Arc::new(move || {
                    if !teardown_view_close.load(std::sync::atomic::Ordering::Acquire) {
                        send_domain(
                            &eq_view_close,
                            Event::Vst3EditorClosed(nid_view_close.clone()),
                        );
                    }
                }));
                window
                    .observe_release(&main_app, cx, move |_, win, _| {
                        teardown_rel.store(true, std::sync::atomic::Ordering::Release);
                        win.remove_window();
                    })
                    .detach();
                editor
            })
        });

        match opened {
            Ok(handle) => {
                let raw = hwnd_slot.load(std::sync::atomic::Ordering::Acquire);
                let _ = handle.update(cx, |_, win, cx| {
                    win.refresh();
                    let _ = cx;
                });
                self.dsp_domain.vst3_editors.insert(
                    node_id.to_string(),
                    Vst3EditorSlot {
                        class_id,
                        module_path: entry.module_path,
                        session,
                        window: handle,
                        hwnd_raw: (raw != 0).then_some(raw),
                        editing_active: false,
                        pending_audio_sync_at: None,
                        teardown,
                    },
                );
                self.sync_vst3_editor_open_flags();
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.status_message.clear();
                }
            }
            Err(err) => {
                session.close();
                set_err(format!("无法打开 VST3 插件宿主窗口：{err}"));
            }
        }
        cx.notify();
    }

    fn select_dsp_scene(&mut self, scene_id: &str, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let settings = rt.app().settings().snapshot();
        let Some(scene) = settings.dsp_scenes.iter().find(|s| s.id == scene_id).cloned() else {
            return;
        };
        self.apply_rack_mutation(true, cx, move |next, m| {
            next.scene_id = Some(scene.id.clone());
            next.graph = scene.graph;
            if let Some(eq_en) = scene.equalizer_enabled {
                next.processing.eq_enabled = eq_en;
            }
            if let Some(cf_en) = scene.crossfeed_enabled {
                next.processing.crossfeed_enabled = cf_en;
            }
            m.selected_scene_id = scene.id;
            Ok(None)
        });
        self.reconcile_vst3_editors_against_draft(cx);
    }

    fn handle_scene_op(&mut self, op: DspSceneOp, cx: &mut Context<Self>) {
        if let DspSceneOp::SetInspectorTab(tab) = op {
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.rack_inspector_tab = tab;
            }
            cx.notify();
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let current_graph = self
            .dsp_draft
            .as_ref()
            .map(|d| d.next.graph.clone())
            .unwrap_or_default();
        let mut selected_after: Option<String> = None;
        let res = rt.app().try_update_settings(|s| {
            if s.dsp_scenes.is_empty() {
                s.dsp_scenes.push(tae::DspScene {
                    extra: Default::default(),
                    id: "scene-default".into(),
                    name: "Default".into(),
                    priority: 0,
                    device_match: None,
                    genre_match: None,
                    graph: current_graph.clone(),
                    equalizer_enabled: None,
                    crossfeed_enabled: None,
                });
            }
            match op {
                DspSceneOp::Create => {
                    let mut n = s.dsp_scenes.len() + 1;
                    let id = loop {
                        let cid = format!("scene-{n}");
                        if !s.dsp_scenes.iter().any(|x| x.id == cid) {
                            break cid;
                        }
                        n += 1;
                    };
                    s.dsp_scenes.push(tae::DspScene {
                        extra: Default::default(),
                        id: id.clone(),
                        name: format!("场景 {n}"),
                        priority: 0,
                        device_match: None,
                        genre_match: None,
                        graph: current_graph.clone(),
                        equalizer_enabled: None,
                        crossfeed_enabled: None,
                    });
                    selected_after = Some(id);
                }
                DspSceneOp::Duplicate(src_id) => {
                    if let Some(src) = s.dsp_scenes.iter().find(|x| x.id == src_id).cloned() {
                        let mut n = s.dsp_scenes.len() + 1;
                        let id = loop {
                            let cid = format!("scene-{n}");
                            if !s.dsp_scenes.iter().any(|x| x.id == cid) {
                                break cid;
                            }
                            n += 1;
                        };
                        let mut copy = src;
                        copy.id = id.clone();
                        copy.name = format!("{} 副本", copy.name);
                        s.dsp_scenes.push(copy);
                        selected_after = Some(id);
                    }
                }
                DspSceneOp::Delete(del_id) => {
                    if s.dsp_scenes.len() > 1 {
                        s.dsp_scenes.retain(|x| x.id != del_id);
                        if s.dsp_pinned_scene_id.as_deref() == Some(del_id.as_str()) {
                            s.dsp_pinned_scene_id = None;
                        }
                        selected_after = s.dsp_scenes.first().map(|x| x.id.clone());
                    }
                }
                DspSceneOp::ToggleEnabled(sid, en) => {
                    if let Some(sc) = s.dsp_scenes.iter_mut().find(|x| x.id == sid) {
                        sc.set_enabled(en);
                    }
                }
                DspSceneOp::Pin(pin_id) => {
                    s.dsp_pinned_scene_id = pin_id;
                }
                DspSceneOp::SetRules(sid, rules_summary) => {
                    if let Some(sc) = s.dsp_scenes.iter_mut().find(|x| x.id == sid) {
                        sc.device_match = None;
                        sc.set_rules(&tae::DspSceneRule {
                            device_ids: rules_summary.effective_device_ids(),
                            backends: rules_summary.effective_backends(),
                            channel_layouts: rules_summary.effective_channel_layouts(),
                            source_kinds: rules_summary.effective_source_kinds(),
                            min_sample_rate: rules_summary.min_sample_rate_hz,
                            max_sample_rate: rules_summary.max_sample_rate_hz,
                        });
                    }
                }
                DspSceneOp::SetPriority(sid, prio) => {
                    if let Some(sc) = s.dsp_scenes.iter_mut().find(|x| x.id == sid) {
                        sc.priority = prio;
                    }
                }
                DspSceneOp::SetInspectorTab(_) => {}
            }
            Ok(())
        });
        if let Err(e) = res {
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.status_message = e.to_string();
            }
        } else {
            let settings = rt.app().settings().snapshot();
            if let Ok(mut g) = self.shared.lock() {
                super::dsp_rack_controller::project_scenes_from_settings(
                    &settings,
                    &mut g.dsp_workspace,
                );
                if let Some(sid) = selected_after.clone() {
                    g.dsp_workspace.selected_scene_id = sid;
                }
                g.dsp_workspace.open_dropdown = None;
            }
            if let Some(sid) = selected_after {
                self.select_dsp_scene(&sid, cx);
            }
        }
        cx.notify();
    }

    fn handle_library_op(&mut self, op: DspLibraryOp, cx: &mut Context<Self>) {
        match op {
            DspLibraryOp::SetFilter(f) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.asset_filter = f;
                }
                cx.notify();
            }
            DspLibraryOp::SetQuery(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.asset_query = q;
                }
                cx.notify();
            }
            DspLibraryOp::ImportIr | DspLibraryOp::ImportCorrection | DspLibraryOp::ImportVst3Asset(_) => {
                let (kind, title) = match op {
                    DspLibraryOp::ImportIr => (
                        tae::DspAssetKind::ImpulseResponse,
                        "选择脉冲响应文件 (WAV / FLAC / AIFF)",
                    ),
                    DspLibraryOp::ImportCorrection => (
                        tae::DspAssetKind::CorrectionProfile,
                        "选择 EQ 校正文件 (TXT / APO)",
                    ),
                    DspLibraryOp::ImportVst3Asset(ref k) if k == "vst3State" => (
                        tae::DspAssetKind::Vst3State,
                        "选择 VST3 状态文件 (.vststate / .bin)",
                    ),
                    _ => (
                        tae::DspAssetKind::Vst3Preset,
                        "选择 VST3 预设文件 (.vstpreset)",
                    ),
                };
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(title.into()),
                });
                let rt = self.runtime.clone();
                cx.spawn(async move |weak, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first().cloned()
                    {
                        let res = rt.as_ref().map(|r| {
                            r.app()
                                .playback()
                                .import_dsp_asset(kind, &path, None)
                                .map_err(|e| e.to_string())
                        });
                        let _ = weak.update(cx, |app, cx| {
                            app.refresh_dsp_library_projection();
                            if let Some(Err(e)) = res
                                && let Ok(mut g) = app.shared.lock()
                            {
                                g.dsp_workspace.status_message = e;
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            DspLibraryOp::RemoveAsset(asset_id) => {
                if let Some(rt) = &self.runtime {
                    let settings = rt.app().settings().snapshot();
                    match rt.app().playback().remove_dsp_asset(&asset_id, &settings) {
                        Ok(()) => self.refresh_dsp_library_projection(),
                        Err(e) => {
                            if let Ok(mut g) = self.shared.lock() {
                                g.dsp_workspace.status_message = e.to_string();
                            }
                        }
                    }
                }
                cx.notify();
            }
            DspLibraryOp::BindAsset(asset_id, target_node_id) => {
                let Some(rt) = &self.runtime else {
                    return;
                };
                let Some(rec) = rt
                    .app()
                    .playback()
                    .dsp_assets_list()
                    .into_iter()
                    .find(|a| a.id == asset_id)
                else {
                    return;
                };
                match rec.kind {
                    tae::DspAssetKind::Profile => return, // Archives are imported through the profile workflow.
                    tae::DspAssetKind::ImpulseResponse => {
                        let stored_path = rec.path.to_string_lossy().into_owned();
                        self.apply_rack_mutation(true, cx, move |next, _m| {
                            let idx = next
                                .graph
                                .nodes
                                .iter()
                                .position(|n| n.id == target_node_id && n.node_type == tae::types::DspNodeType::Convolver)
                                .or_else(|| next.graph.nodes.iter().position(|n| n.node_type == tae::types::DspNodeType::Convolver))
                                .ok_or("当前场景没有卷积处理器节点")?;
                            let node = &mut next.graph.nodes[idx];
                            node.params.remove("impulseAssetId");
                            node.params.insert("impulseResponseAssetId".into(), rec.id.into());
                            node.params.insert("impulseResponsePath".into(), stored_path.clone().into());
                            next.processing.convolver_ir_path = stored_path;
                            Ok(Some(node.id.clone()))
                        });
                    }
                    tae::DspAssetKind::CorrectionProfile => {
                        let Ok(text) = std::fs::read_to_string(&rec.path) else {
                            return;
                        };
                        let Ok(parsed) = tae::parse_correction_profile_text(&text) else {
                            return;
                        };
                        self.apply_rack_mutation(true, cx, move |next, _m| {
                            next.processing.eq_mode = "parametric".into();
                            next.processing.eq_preamp = parsed.preamp_db;
                            next.processing.eq_bands = parsed.bands.clone();
                            if let Some(n) = next
                                .graph
                                .nodes
                                .iter_mut()
                                .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
                            {
                                n.params.insert("mode".into(), "parametric".into());
                                n.params.insert("preampDb".into(), parsed.preamp_db.into());
                                n.params.insert("bands".into(), serde_json::json!(parsed.bands));
                                n.params.insert("correctionAssetId".into(), rec.id.into());
                            }
                            Ok(None)
                        });
                    }
                    tae::DspAssetKind::Vst3Preset | tae::DspAssetKind::Vst3State => {
                        let stored_path = rec.path.to_string_lossy().into_owned();
                        let fmt = if rec.kind == tae::DspAssetKind::Vst3Preset {
                            "preset"
                        } else {
                            "componentState"
                        };
                        self.apply_rack_mutation(true, cx, move |next, _m| {
                            let idx = next
                                .graph
                                .nodes
                                .iter()
                                .position(|n| n.id == target_node_id && n.node_type == tae::types::DspNodeType::Vst3Plugin)
                                .or_else(|| next.graph.nodes.iter().position(|n| n.node_type == tae::types::DspNodeType::Vst3Plugin))
                                .ok_or("当前场景没有 VST3 插件节点")?;
                            let node = &mut next.graph.nodes[idx];
                            node.params.remove("stateAssetId");
                            node.params.insert("vst3StateAssetId".into(), rec.id.into());
                            node.params.insert("vst3StatePath".into(), stored_path.into());
                            node.params.insert("vst3StateFormat".into(), fmt.into());
                            Ok(Some(node.id.clone()))
                        });
                    }
                }
                self.refresh_dsp_library_projection();
            }
        }
    }

    fn handle_vst3_op(&mut self, op: DspVst3Op, cx: &mut Context<Self>) {
        match op {
            DspVst3Op::ToggleEnabled(on) => {
                if !on {
                    self.close_all_vst3_editors(cx);
                }
                if let Some(rt) = &self.runtime {
                    rt.app().playback().set_vst3_enabled(on);
                    if self.dsp_draft.as_ref().is_some_and(|d| {
                        d.next
                            .graph
                            .nodes
                            .iter()
                            .any(|n| n.node_type == tae::types::DspNodeType::Vst3Plugin)
                    }) {
                        self.reload_rack(cx);
                    } else {
                        self.refresh_dsp_library_projection();
                    }
                } else if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.vst3_enabled = on;
                }
                self.reconcile_vst3_editors_against_draft(cx);
                cx.notify();
            }
            DspVst3Op::AddRoot => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("选择 VST3 插件扫描目录".into()),
                });
                let rt = self.runtime.clone();
                cx.spawn(async move |weak, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(dir) = paths.first().cloned()
                    {
                        if let Some(r) = &rt {
                            r.app().playback().add_vst3_scan_root(dir);
                        }
                        let _ = weak.update(cx, |app, cx| {
                            app.refresh_dsp_library_projection();
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            DspVst3Op::RemoveRoot(dir) => {
                if let Some(rt) = &self.runtime {
                    rt.app().playback().remove_vst3_scan_root(Path::new(&dir));
                    self.refresh_dsp_library_projection();
                }
                cx.notify();
            }
            DspVst3Op::Unquarantine(key) => {
                if let Some(rt) = &self.runtime {
                    rt.app().playback().unquarantine_vst3(&key);
                    self.refresh_dsp_library_projection();
                }
                cx.notify();
            }
            DspVst3Op::SetPluginEnabled(key, en) => {
                if let Some(rt) = &self.runtime {
                    rt.app().playback().set_vst3_plugin_enabled(&key, en);
                    self.refresh_dsp_library_projection();
                }
                if !en {
                    self.reconcile_vst3_editors_against_draft(cx);
                }
                cx.notify();
            }
            DspVst3Op::AssignStateAsset(node_id, asset_id) => {
                if let Some(aid) = asset_id {
                    self.handle_library_op(DspLibraryOp::BindAsset(aid, node_id), cx);
                }
            }
        }
    }

    fn scan_vst3_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = tokio::task::spawn_blocking(move || {
                rt.app()
                    .playback()
                    .scan_vst3_plugins()
                    .map(|v| v.len())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x);
            send_domain(&queue, Event::ScanVst3Done(res));
        })
        .detach();
    }

    fn handle_tedsp_op(&mut self, op: DspTedspOp, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        match op {
            DspTedspOp::Export => {
                let picker = cx.prompt_for_new_path(Path::new("."), Some("twilight-scenes.tedsp"));
                cx.spawn(async move |weak, cx| {
                    if let Ok(Ok(Some(path))) = picker.await {
                        let settings = rt.app().settings().snapshot();
                        let res = rt
                            .app()
                            .playback()
                            .export_tedsp("Twilight Echo Scenes", &settings)
                            .and_then(|bytes| std::fs::write(&path, bytes).map_err(Into::into))
                            .map_err(|e| e.to_string());
                        let _ = weak.update(cx, |app, cx| {
                            if let Ok(mut g) = app.shared.lock() {
                                g.dsp_workspace.status_message = match res {
                                    Ok(()) => format!("已导出场景包：{}", path.display()),
                                    Err(e) => format!("导出 .tedsp 失败：{e}"),
                                };
                                g.dsp_workspace.open_dropdown = None;
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            DspTedspOp::Import => {
                let current_scene_id = self
                    .dsp_draft
                    .as_ref()
                    .and_then(|d| d.next.scene_id.clone())
                    .or_else(|| {
                        rt.app()
                            .playback()
                            .native()
                            .and_then(|s| s.dsp.rack_state().scene_id)
                    });
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("导入 Twilight Echo 场景包 (.tedsp)".into()),
                });
                cx.spawn(async move |weak, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first().cloned()
                    {
                        let res = std::fs::read(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                rt.app()
                                    .playback()
                                    .import_tedsp(&bytes)
                                    .map_err(|e| e.to_string())
                            })
                            .and_then(|outcome| {
                                apply_tedsp_import_to_runtime(
                                    rt.app(),
                                    &outcome,
                                    current_scene_id.as_deref(),
                                )
                            });
                        let _ = weak.update(cx, |app, cx| {
                            if let Ok((_, Some(_))) = &res {
                                app.reload_rack(cx);
                                app.reconcile_vst3_editors_against_draft(cx);
                            } else {
                                app.refresh_dsp_library_projection();
                            }
                            if let Ok(mut g) = app.shared.lock() {
                                g.dsp_workspace.status_message = match res {
                                    Ok((n, _)) => format!("已导入 {n} 个 DSP 场景"),
                                    Err(e) => format!("导入 .tedsp 失败：{e}"),
                                };
                                g.dsp_workspace.open_dropdown = None;
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn handle_audition_op(&mut self, op: DspAuditionOp, cx: &mut Context<Self>) {
        match op {
            DspAuditionOp::SetStartSeconds(s) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.audition.start_seconds = s.clamp(0.0, 600.0);
                }
                cx.notify();
            }
            DspAuditionOp::SetDurationSeconds(d) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.audition.duration_seconds = d.clamp(10.0, 60.0);
                }
                cx.notify();
            }
            DspAuditionOp::MeasureAndMatch => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let (info, audition, dsp_state) = {
                    let Some(stack) = rt.app().playback().native() else {
                        return;
                    };
                    let info = match stack.engine.playback_info() {
                        Ok(i) => i,
                        Err(err) => {
                            if let Ok(mut g) = self.shared.lock() {
                                g.dsp_workspace.audition.busy = false;
                                g.dsp_workspace.audition.active = false;
                                g.dsp_workspace.audition.status_label = err.to_string();
                            }
                            cx.notify();
                            return;
                        }
                    };
                    (info, std::sync::Arc::clone(&stack.audition), stack.dsp.rack_state())
                };
                let rack_state = self
                    .dsp_draft
                    .as_ref()
                    .map(|d| d.next.clone())
                    .unwrap_or(dsp_state);
                let preflight_err = if info.state == tae::types::PlaybackState::Stopped {
                    Some("请先开始播放本地 PCM 曲目".to_string())
                } else {
                    tae::dsp::validate_audition_preflight(
                        &info.source,
                        Some(&info),
                        &rack_state.processing,
                        &rack_state.graph,
                    )
                    .err()
                };
                if let Some(err) = preflight_err {
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.audition.busy = false;
                        g.dsp_workspace.audition.active = false;
                        g.dsp_workspace.audition.unsupported_reason = Some(err.clone());
                        g.dsp_workspace.audition.status_label = err.clone();
                        g.dsp_workspace.status_message = err;
                    }
                    cx.notify();
                    return;
                }
                let (start_s, dur_s) = self
                    .shared
                    .lock()
                    .map(|mut g| {
                        g.dsp_workspace.audition.unsupported_reason = None;
                        g.dsp_workspace.audition.busy = true;
                        g.dsp_workspace.audition.snapshot_a_label = "正在测量 A 原始参考...".into();
                        g.dsp_workspace.audition.status_label = "正在测量参考响度并校准...".into();
                        (
                            g.dsp_workspace.audition.start_seconds,
                            g.dsp_workspace.audition.duration_seconds.clamp(10.0, 60.0),
                        )
                    })
                    .unwrap_or((0.0, 10.0));
                let src = info.source.clone();
                let start = start_s.min((info.duration - 10.0).max(0.0));
                let end = (start + dur_s).min(info.duration.max(start + 10.0));
                self.dsp_domain.last_audition_source = Some(src.clone());
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = tokio::task::spawn_blocking(move || {
                        audition
                            .measure_and_calibrate(
                                &src,
                                start,
                                end,
                                rack_state.processing,
                                rack_state.graph,
                                80,
                            )
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|x| x);
                    send_domain(&queue, Event::AuditionFinished(res));
                })
                .detach();
                cx.notify();
            }
        }
    }

    pub(super) fn dispatch_dsp_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::ProfileRouteChanged => {
                if self.output_extras_open {
                    self.output_deck_action(twilight_shell::hifi_output::Action::Refresh, cx);
                }
                self.last_telemetry_poll = Instant::now() - Duration::from_millis(501);
            }
            AppEvent::SignalAvailability(result) => self.shell.update(cx, |s, cx| {
                let h = &mut s.model.hifi.signal;
                h.capabilities_loaded = true;
                match result {
                    Ok(yes) => h.exclusive_available = yes,
                    Err(e) => {
                        h.exclusive_available = false;
                        h.error = format!("无法读取音频设备：{e}")
                    }
                }
                cx.notify()
            }),
            AppEvent::OutputDeckReady(r) => self.output_deck_ready(*r, cx),
            AppEvent::DspDeckSaved(result) => self.dsp_deck_saved(result, cx),
            AppEvent::SignalSwitched(result) => self.signal_switched(result, cx),
            AppEvent::DspSelectTab(tab) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.active_tab = tab;
                }
                cx.notify();
            }
            AppEvent::DspSelectNode(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.selected_node_id = Some(id);
                }
                cx.notify();
            }
            AppEvent::DspSelectBand(i) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.selected_band_idx = i;
                }
                cx.notify();
            }
            AppEvent::DspApplyOpra(id)=>self.apply_headphone(Some(id),cx),
            AppEvent::DspSearchOpra(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.opra_query = q;
                }
                self.load_opra(false,cx);
                cx.notify();
            }
            AppEvent::DspDropdown(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.open_dropdown = id;
                }
                cx.notify();
            }
            AppEvent::DspRevert => {
                self.reload_rack(cx);
                self.reconcile_vst3_editors_against_draft(cx);
            }
            AppEvent::DspApply => self.save_rack(cx),
            AppEvent::DspRemoveNode(id) => {
                self.edit_rack(AppEvent::DspRemoveNode(id.clone()), cx);
                self.close_vst3_editor(&id, cx);
            }
            edit @ (AppEvent::DspToggleEnabled(_)
            | AppEvent::DspToggleEq(_)
            | AppEvent::DspSetEqMode(_)
            | AppEvent::DspSetEqPreamp(_)
            | AppEvent::DspUpdateEqBand(_, _)
            | AppEvent::DspApplyPreset(_)
            | AppEvent::DspToggleNode(_, _)
            | AppEvent::DspMoveNode(_, _)
            | AppEvent::DspAddNode(_)
            | AppEvent::DspParams(_, _)
            ) => self.edit_rack(edit, cx),
            AppEvent::OpenDspTool => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
            }
            _ => {}
        }
    }

    pub(super) fn handle_dsp_shell_action(&mut self, action: ShellAction, cx: &mut Context<Self>) {
        match action {
            ShellAction::DspDeck(a) => self.dsp_deck_action(a, cx),
            ShellAction::OpenDspSettings => {
                self.shell.update(cx, |s, _| s.model.hifi.open = false);
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.active_section = SettingsSectionKey::Playback;
                    g.settings_workspace.active_anchor = Some("dsp".into());
                    g.settings_workspace.search_query.clear();
                }
            }
            ShellAction::HifiOutput(a) => self.output_deck_action(a, cx),
            ShellAction::SignalSwitch(k, on) => self.signal_switch(k, on, cx),
            ShellAction::OpenEqualizer => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn build_dsp_actions(eq: SharedEventQueue) -> DspWorkspaceActions {
    let q_tab = eq.clone();
    let q_dsp = eq.clone();
    let q_eq = eq.clone();
    let q_eq_mode = eq.clone();
    let q_eq_preamp = eq.clone();
    let q_band = eq.clone();
    let q_band_upd = eq.clone();
    let q_pre = eq.clone();
    let q_node = eq.clone();
    let q_node_tog = eq.clone();
    let q_node_move = eq.clone();
    let q_node_add = eq.clone();
    let q_node_rem = eq.clone();
    let q_opra_q = eq.clone();
    let q_opra_a = eq.clone();
    let q_number = eq.clone();
    let q_apply = eq.clone();
    let q_revert = eq.clone();
    let q_dropdown = eq.clone();
    let q_conv = eq.clone();
    let q_conv_ir = eq.clone();
    let q_stereo = eq.clone();
    let q_scene_sel = eq.clone();
    let q_scene_op = eq.clone();
    let q_node_param = eq.clone();
    let q_node_reset = eq.clone();
    let q_out_stage = eq.clone();
    let q_eq_cnt = eq.clone();
    let q_eq_op = eq.clone();
    let q_undo = eq.clone();
    let q_redo = eq.clone();
    let q_lib = eq.clone();
    let q_vst3_op = eq.clone();
    let q_vst3_scan = eq.clone();
    let q_vst3_assign = eq.clone();
    let q_vst3_param = eq.clone();
    let q_vst3_page = eq.clone();
    let q_vst3_open = eq.clone();
    let q_vst3_close = eq.clone();
    let q_tedsp = eq.clone();
    let q_aud_tog = eq.clone();
    let q_aud_br = eq.clone();
    let q_aud_op = eq.clone();
    let q_ov_op = eq.clone();
    let q_buf_draft = eq.clone();
    let q_buf_apply = eq.clone();
    let q_detach = eq.clone();
    let q_focus_det = eq.clone();
    let q_dock_det = eq;

    DspWorkspaceActions {
        on_select_tab: Some(std::rc::Rc::new(move |tab, _, _| {
            push_event(&q_tab, AppEvent::DspSelectTab(tab));
        })),
        on_toggle_dsp: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_dsp, AppEvent::DspToggleEnabled(en));
        })),
        on_select_scene: Some(std::rc::Rc::new(move |id, _, _| {
            send_domain(&q_scene_sel, Event::SelectScene(id));
        })),
        on_toggle_eq: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_eq, AppEvent::DspToggleEq(en));
        })),
        on_set_eq_mode: Some(std::rc::Rc::new(move |mode, _, _| {
            push_event(&q_eq_mode, AppEvent::DspSetEqMode(mode));
        })),
        on_set_eq_band_count: Some(std::rc::Rc::new(move |cnt, _, _| {
            send_domain(&q_eq_cnt, Event::SetEqBandCount(cnt));
        })),
        on_eq_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_eq_op, Event::EqOp(op));
        })),
        on_set_eq_preamp: Some(std::rc::Rc::new(move |db, _, _| {
            push_event(&q_eq_preamp, AppEvent::DspSetEqPreamp(db));
        })),
        on_select_eq_band: Some(std::rc::Rc::new(move |idx, _, _| {
            push_event(&q_band, AppEvent::DspSelectBand(idx));
        })),
        on_update_eq_band: Some(std::rc::Rc::new(move |idx, band, _, _| {
            push_event(&q_band_upd, AppEvent::DspUpdateEqBand(idx, band));
        })),
        on_apply_eq_preset: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_pre, AppEvent::DspApplyPreset(id));
        })),
        on_select_node: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_node, AppEvent::DspSelectNode(id));
        })),
        on_toggle_node: Some(std::rc::Rc::new(move |id, en, _, _| {
            push_event(&q_node_tog, AppEvent::DspToggleNode(id, en));
        })),
        on_move_node: Some(std::rc::Rc::new(move |from, to, _, _| {
            push_event(&q_node_move, AppEvent::DspMoveNode(from, to));
        })),
        on_add_node: Some(std::rc::Rc::new(move |kind, _, _| {
            push_event(&q_node_add, AppEvent::DspAddNode(kind));
        })),
        on_remove_node: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_node_rem, AppEvent::DspRemoveNode(id));
        })),
        on_import_convolver_ir: Some(std::rc::Rc::new(move |id, _, _| {
            send_domain(&q_conv_ir, Event::ImportConvolverIr(id));
        })),
        on_search_opra: Some(std::rc::Rc::new(move |q, _, _| {
            push_event(&q_opra_q, AppEvent::DspSearchOpra(q));
        })),
        on_apply_opra: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_opra_a, AppEvent::DspApplyOpra(id));
        })),
        on_number_param: Some(std::rc::Rc::new(move |id, key, v, _, _| {
            push_event(&q_number, AppEvent::DspParams(id, vec![(key, v)]))
        })),
        on_node_param: Some(std::rc::Rc::new(move |id, key, val, _, _| {
            send_domain(&q_node_param, Event::NodeParam(id, key, val))
        })),
        on_reset_node_params: Some(std::rc::Rc::new(move |id, _, _| {
            send_domain(&q_node_reset, Event::ResetNodeParams(id))
        })),
        on_revert: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_revert, AppEvent::DspRevert)
        })),
        on_toggle_dropdown: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_dropdown, AppEvent::DspDropdown(id))
        })),
        on_update_convolver: Some(std::rc::Rc::new(move |id, v, _, _| {
            send_domain(&q_conv, Event::UpdateConvolver(id, v))
        })),
        on_update_stereo: Some(std::rc::Rc::new(move |id, v, _, _| {
            push_event(
                &q_stereo,
                AppEvent::DspParams(
                    id,
                    vec![
                        ("width".into(), v.width),
                        ("balance".into(), v.balance),
                        ("midGainDb".into(), v.mid_gain_db),
                        ("sideGainDb".into(), v.side_gain_db),
                    ],
                ),
            )
        })),
        on_update_output_stage: Some(std::rc::Rc::new(move |stage, _, _| {
            send_domain(&q_out_stage, Event::UpdateOutputStage(stage))
        })),
        on_undo: Some(std::rc::Rc::new(move |_, _| {
            send_domain(&q_undo, Event::Undo)
        })),
        on_redo: Some(std::rc::Rc::new(move |_, _| {
            send_domain(&q_redo, Event::Redo)
        })),
        on_scene_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_scene_op, Event::SceneOp(op))
        })),
        on_library_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_lib, Event::LibraryOp(op))
        })),
        on_vst3_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_vst3_op, Event::Vst3Op(op))
        })),
        on_scan_vst3: Some(std::rc::Rc::new(move |_, _| {
            send_domain(&q_vst3_scan, Event::ScanVst3)
        })),
        on_assign_vst3: Some(std::rc::Rc::new(move |nid, cid, _, _| {
            send_domain(&q_vst3_assign, Event::AssignVst3(nid, cid))
        })),
        on_set_vst3_param: Some(std::rc::Rc::new(move |nid, pid, v, _, _| {
            send_domain(&q_vst3_param, Event::SetVst3Param(nid, pid, v))
        })),
        on_set_vst3_page: Some(std::rc::Rc::new(move |page, _, _| {
            send_domain(&q_vst3_page, Event::SetVst3Page(page))
        })),
        on_open_vst3_editor: Some(std::rc::Rc::new(move |node_id, window, cx| {
            let display_id = window.display(cx).map(|d| d.id());
            let scale_factor = Some(window.scale_factor());
            send_domain(
                &q_vst3_open,
                Event::OpenVst3Editor {
                    node_id,
                    display_id,
                    scale_factor,
                },
            );
        })),
        on_close_vst3_editor: Some(std::rc::Rc::new(move |node_id, _, _| {
            send_domain(&q_vst3_close, Event::CloseVst3Editor(node_id))
        })),
        on_tedsp_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_tedsp, Event::TedspOp(op))
        })),
        on_toggle_audition: Some(std::rc::Rc::new(move |on, _, _| {
            send_domain(&q_aud_tog, Event::AuditionToggle(on))
        })),
        on_switch_audition_branch: Some(std::rc::Rc::new(move |br, _, _| {
            send_domain(&q_aud_br, Event::AuditionBranch(br))
        })),
        on_audition_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_aud_op, Event::AuditionOp(op))
        })),
        on_overview_op: Some(std::rc::Rc::new(move |op, _, _| {
            send_domain(&q_ov_op, Event::OverviewOp(op))
        })),
        on_set_buffer_draft: Some(std::rc::Rc::new(move |f, _, _| {
            send_domain(&q_buf_draft, Event::SetBufferDraft(f))
        })),
        on_apply_buffer: Some(std::rc::Rc::new(move |f, _, _| {
            send_domain(&q_buf_apply, Event::ApplyBuffer(f))
        })),
        on_open_detached: Some(std::rc::Rc::new(move |window, cx| {
            let main_window = Some(window.window_handle());
            let main_hwnd = twilight_windows::auxiliary::dsp_editor::extract_hwnd_raw(window);
            let display_id = window.display(cx).map(|d| d.id());
            send_domain(
                &q_detach,
                Event::OpenDetachedWindow {
                    main_window,
                    main_hwnd,
                    display_id,
                },
            );
        })),
        on_focus_detached: Some(std::rc::Rc::new(move |_, _| {
            send_domain(&q_focus_det, Event::FocusDetachedWindow)
        })),
        on_dock_detached: Some(std::rc::Rc::new(move |_, _| {
            send_domain(&q_dock_det, Event::DockDetachedWindow)
        })),
        on_apply: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_apply, AppEvent::DspApply);
        })),
    }
}

pub(super) fn render_dsp_workspace(model: &DspWorkspaceModel, eq: SharedEventQueue) -> AnyElement {
    render_dsp_view(model, eq, false)
}

pub(super) fn render_dsp_console(model: &DspWorkspaceModel, eq: SharedEventQueue) -> AnyElement {
    render_dsp_view(model, eq, true)
}

fn render_dsp_view(model: &DspWorkspaceModel, eq: SharedEventQueue, embedded: bool) -> AnyElement {
    let actions = build_dsp_actions(eq);
    let _curve_smoke = compute_composite_response(
        &model.eq_bands,
        model.eq_preamp_db,
        model.eq_mode,
        model.eq_sample_rate_hz,
        32,
    );
    AudioWorkspaceView::new("dsp-workspace", model.clone())
        .embedded_console(embedded)
        .actions(actions)
        .size_full()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{apply_assign_vst3_to_node, apply_vst3_param_to_node};
    use serde_json::Map;
    use twilight_core::tae;
    use twilight_core::tae::types::{DspGraphConfig, DspNode, DspNodeType};
    use twilight_core::tae::vst3::{Vst3CatalogService, Vst3ParameterDescriptor, Vst3PluginEntry};
    use twilight_ui::workspaces::dsp_workspace::{DspWorkspaceModel, EqResponseView};

    #[test]
    fn dsp_meter_preserves_real_zeros_and_clears_missing_windows() {
        let mut m = DspWorkspaceModel::default();
        let status: tae::types::DspGraphStatus = serde_json::from_value(serde_json::json!({
            "meter": {"updatedAt": 123, "integratedLufs": -18.5, "momentaryLufs": -20.1,
                "shortTermLufs": null, "truePeakDb": 0, "loudnessRangeLu": null,
                "correlation": 0, "clipCount": 0}, "averageProcessMs": 0.008
        })).unwrap();
        m.overview.paused = true;
        m.overview.lufs_short_term = Some(-16.);
        assert!(super::update_meter(&mut m, status.meter));
        assert_eq!(m.overview.lufs_integrated, Some(-18.5));
        assert_eq!(m.overview.lufs_short_term, None);
        assert_eq!(m.overview.true_peak_db, Some(0.));
        assert_eq!(m.overview.lra_lu, None);
        assert_eq!(m.overview.correlation, Some(0.));
        assert_eq!(m.output_stage.clip_count, Some(0));
        m.overview.process_ms = status.average_process_ms;
        assert_eq!(m.overview.process_ms_label(), "<0.01");
        assert!(super::update_meter(&mut m, None));
        assert_eq!(m.overview.lufs_integrated, None);
        assert_eq!(m.overview.true_peak_db, None);
        assert_eq!(m.output_stage.clip_count, None);
        assert!(!super::update_meter(&mut m, Some(tae::types::DspMeterSnapshot {
            integrated_lufs: Some(0.), ..Default::default()
        })));
    }

    #[test]
    fn dsp_output_latency_uses_the_device_and_rejects_unavailable_values() {
        let mut info = tae::types::PlaybackInfo::default();
        assert_eq!(super::output_latency_ms(&info), None);
        info.latency_ms = 15.;
        info.output_info.latency_ms = f64::NAN;
        assert_eq!(super::output_latency_ms(&info), Some(15.));
        info.output_info.latency_ms = 6.25;
        assert_eq!(super::output_latency_ms(&info), Some(6.25));
    }

    #[test]
    fn assign_vst3_materializes_unbypassed_and_readonly_param_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mod_path = dir.path().join("StudioEq.vst3");
        std::fs::write(&mod_path, b"vst3-dummy").unwrap();
        let mod_sha = tae::vst3::sha256_file_hex(&mod_path).unwrap();

        let entry = Vst3PluginEntry {
            class_id: "CID-STUDIO-EQ-1".into(),
            name: "Studio EQ".into(),
            vendor: "TestVendor".into(),
            category: "Fx|EQ".into(),
            sub_categories: String::new(),
            version: "1.0.0".into(),
            has_editor: false,
            latency_samples: 0,
            module_path: mod_path.clone(),
            sha256: mod_sha,
            quarantined: false,
            quarantine_reason: String::new(),
            parameters: vec![
                Vst3ParameterDescriptor {
                    id: 1,
                    title: "Mix".into(),
                    short_title: "Mix".into(),
                    units: "%".into(),
                    step_count: 100,
                    default_normalized_value: 1.0,
                    is_read_only: false,
                    is_automatable: true,
                    is_bypass: false,
                },
                Vst3ParameterDescriptor {
                    id: 2,
                    title: "Meter".into(),
                    short_title: "Mtr".into(),
                    units: "dB".into(),
                    step_count: 0,
                    default_normalized_value: 0.0,
                    is_read_only: true,
                    is_automatable: false,
                    is_bypass: false,
                },
            ],
        };

        let mut node = DspNode {
            id: "vst-1".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: true,
            params: Map::new(),
            extra: Map::new(),
            label: None,
        };

        // Missing catalog entry must fail cleanly rather than inserting empty module/class keys
        assert!(apply_assign_vst3_to_node(&mut node, "CID-MISSING", None).is_err());
        assert!(!node.params.contains_key("vst3ModulePath"));

        // Valid assignment populates canonical keys and clears bypass when materialized
        apply_assign_vst3_to_node(&mut node, &entry.class_id, Some(&entry)).unwrap();
        assert_eq!(
            node.params.get("vst3ModulePath").and_then(|v| v.as_str()),
            Some(mod_path.to_string_lossy().as_ref())
        );
        assert_eq!(
            node.params.get("vst3ClassId").and_then(|v| v.as_str()),
            Some("CID-STUDIO-EQ-1")
        );

        let host = Vst3CatalogService::default();
        host.set_allowed_roots(vec![dir.path().to_path_buf()]);
        host.register_entry(entry.clone());
        host.materialize_dsp_node(&mut node);
        assert!(
            !node.bypassed,
            "expected assigned VST3 node to materialize unbypassed: params={:?}",
            node.params
        );

        // Read-only parameter must be rejected, writable parameter succeeds
        assert!(apply_vst3_param_to_node(&mut node, 2, 0.75, std::slice::from_ref(&entry)).is_err());
        apply_vst3_param_to_node(&mut node, 1, 0.42, &[entry]).unwrap();
        let param_map = node
            .params
            .get("parameters")
            .and_then(|v| v.as_object())
            .unwrap();
        assert!(param_map.get("2").is_none());
        assert!((param_map.get("1").and_then(|v| v.as_f64()).unwrap() - 0.42).abs() < 1e-6);
    }

    #[test]
    fn bind_asset_blocks_removal_and_tedsp_roundtrips_canonical_keys() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        let ir_path = src_dir.join("room.wav");
        let preset_path = src_dir.join("warm.vstpreset");
        let extra_path = src_dir.join("unused.wav");
        std::fs::write(&ir_path, b"RIFF0000WAVEfmt ").unwrap();
        std::fs::write(&preset_path, b"VST3PRESETDATA").unwrap();
        std::fs::write(&extra_path, b"RIFF0000WAVEunused").unwrap();

        let mut lib = tae::DspAssetLibrary::load(dir.path().join("lib")).unwrap();
        let ir_rec = lib
            .import_file(tae::DspAssetKind::ImpulseResponse, &ir_path, Some("Room IR"))
            .unwrap();
        let preset_rec = lib
            .import_file(tae::DspAssetKind::Vst3Preset, &preset_path, Some("Warm Preset"))
            .unwrap();
        let unused_rec = lib
            .import_file(tae::DspAssetKind::ImpulseResponse, &extra_path, Some("Unused IR"))
            .unwrap();

        let mut graph = DspGraphConfig::default();
        let mut conv = DspNode {
            id: "conv-1".into(),
            node_type: DspNodeType::Convolver,
            enabled: true,
            bypassed: false,
            params: Map::new(),
            extra: Map::new(),
            label: None,
        };
        conv.params
            .insert("impulseResponseAssetId".into(), ir_rec.id.clone().into());
        conv.params
            .insert("impulseResponsePath".into(), ir_rec.path.to_string_lossy().into_owned().into());

        let mut vst = DspNode {
            id: "vst-1".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params: Map::new(),
            extra: Map::new(),
            label: None,
        };
        vst.params
            .insert("vst3StateAssetId".into(), preset_rec.id.clone().into());
        vst.params
            .insert("vst3StatePath".into(), preset_rec.path.to_string_lossy().into_owned().into());
        vst.params.insert("vst3StateFormat".into(), "preset".into());
        graph.nodes.push(conv);
        graph.nodes.push(vst);

        // Ref-counted removal must fail while bound to graph
        assert!(lib.remove(&ir_rec.id, &[], Some(&graph)).is_err());
        assert!(lib.remove(&preset_rec.id, &[], Some(&graph)).is_err());
        assert!(lib.remove(&unused_rec.id, &[], Some(&graph)).is_ok());

        let scene = tae::DspScene {
            extra: Map::new(),
            id: "sc-canon".into(),
            name: "Canonical Scene".into(),
            priority: 0,
            device_match: None,
            genre_match: None,
            graph,
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        let assets_snapshot = lib.list();
        let bytes =
            tae::export_tedsp_archive_bytes("canon-pack", &[scene], None, &assets_snapshot)
                .unwrap();

        let mut lib2 = tae::DspAssetLibrary::load(dir.path().join("lib2")).unwrap();
        let imported = tae::import_tedsp_archive(&bytes, &mut lib2).unwrap();
        assert_eq!(imported.scenes.len(), 1);
        assert_eq!(imported.imported_assets.len(), 2);
        let sc2 = &imported.scenes[0];
        let conv2 = sc2
            .graph
            .nodes
            .iter()
            .find(|n| n.node_type == DspNodeType::Convolver)
            .unwrap();
        let new_ir_id = conv2
            .params
            .get("impulseResponseAssetId")
            .and_then(|v| v.as_str())
            .unwrap();
        assert!(lib2.get(new_ir_id).is_some());
        let vst2 = sc2
            .graph
            .nodes
            .iter()
            .find(|n| n.node_type == DspNodeType::Vst3Plugin)
            .unwrap();
        let new_preset_id = vst2
            .params
            .get("vst3StateAssetId")
            .and_then(|v| v.as_str())
            .unwrap();
        assert!(lib2.get(new_preset_id).is_some());
        assert_eq!(
            vst2.params.get("vst3StateFormat").and_then(|v| v.as_str()),
            Some("preset")
        );
    }

    #[test]
    fn autoeq_csv_import_populates_headphone_fr_switches_view_and_clears_cleanly() {
        let mut m = DspWorkspaceModel::default();
        assert_eq!(m.eq_response_view, EqResponseView::Dsp);
        assert!(m.headphone_fr.is_none());

        let csv = "frequency,raw,smoothed,target\n20,1.0,1.2,4.0\n1000,-1.0,-0.8,0.0\n20000,-5.0,-4.5,-2.0\n";
        super::apply_auto_eq_csv_text(&mut m, "HD650", csv).unwrap();
        assert_eq!(m.eq_response_view, EqResponseView::Headphone);
        assert!(m.fr_import_error.is_none());
        let fr = m.headphone_fr.as_ref().unwrap();
        assert_eq!(fr.source_name, "HD650");
        assert_eq!(
            fr.source_column,
            twilight_ui::workspaces::dsp_workspace::AutoEqSourceColumn::Smoothed
        );
        assert_eq!(fr.source_curve.len(), 3);

        assert!(super::apply_eq_ui_op(
            &mut m,
            &twilight_ui::workspaces::dsp_workspace::DspEqOp::SetResponseView(
                twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp
            )
        ));
        assert_eq!(
            m.eq_response_view,
            twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp
        );
        assert!(super::apply_eq_ui_op(
            &mut m,
            &twilight_ui::workspaces::dsp_workspace::DspEqOp::SetResponseView(
                twilight_ui::workspaces::dsp_workspace::EqResponseView::Headphone
            )
        ));
        assert_eq!(
            m.eq_response_view,
            twilight_ui::workspaces::dsp_workspace::EqResponseView::Headphone
        );

        assert!(super::apply_eq_ui_op(
            &mut m,
            &twilight_ui::workspaces::dsp_workspace::DspEqOp::ClearAutoEqCsv
        ));
        assert!(m.headphone_fr.is_none());
        assert!(m.fr_import_error.is_none());
        assert_eq!(
            m.eq_response_view,
            twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp
        );
    }

    #[test]
    fn set_response_view_headphone_requires_imported_fr_and_invalid_csv_sets_error() {
        let mut m = DspWorkspaceModel::default();
        assert!(super::apply_eq_ui_op(
            &mut m,
            &twilight_ui::workspaces::dsp_workspace::DspEqOp::SetResponseView(
                twilight_ui::workspaces::dsp_workspace::EqResponseView::Headphone
            )
        ));
        // Must NOT transition to Headphone when headphone_fr is None.
        assert_eq!(
            m.eq_response_view,
            twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp
        );

        let err = super::apply_auto_eq_csv_text(&mut m, "Broken", "frequency,target\n20,0\n1000,0\n")
            .unwrap_err();
        assert!(!err.is_empty());
        assert!(m.headphone_fr.is_none());
        assert_eq!(m.fr_import_error.as_deref(), Some(err.as_str()));
        assert_eq!(
            m.eq_response_view,
            twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp
        );
    }

    #[test]
    fn tedsp_import_immediately_updates_active_scene_in_dsp_orchestrator() {
        let dir = tempfile::tempdir().unwrap();
        let engine = std::sync::Arc::new(tae::Engine::new().unwrap());
        let core = twilight_core::AppCore::bootstrap(
            twilight_core::AppCorePaths::isolated(dir.path()),
            Some(engine),
            false,
        )
        .unwrap();

        let initial_scene = tae::DspScene {
            extra: Map::new(),
            id: "sc-live".into(),
            name: "Live Scene".into(),
            priority: 10,
            device_match: None,
            genre_match: None,
            graph: DspGraphConfig::default(),
            equalizer_enabled: Some(false),
            crossfeed_enabled: None,
        };
        core.try_update_settings(|s| {
            s.dsp_scenes = vec![initial_scene];
            s.dsp_pinned_scene_id = Some("sc-live".into());
            Ok(())
        })
        .unwrap();

        let mut updated_scene = core.settings().snapshot().dsp_scenes[0].clone();
        updated_scene.equalizer_enabled = Some(true);
        updated_scene.graph.nodes.push(DspNode {
            extra: Map::new(),
            id: "lim-imported".into(),
            node_type: DspNodeType::Limiter,
            enabled: true,
            bypassed: false,
            params: Map::new(),
            label: None,
        });
        let outcome = tae::TedspImportOutcome {
            profile_name: "Imported Pack".into(),
            scenes: vec![updated_scene],
            pinned_scene_id: Some("sc-live".into()),
            imported_assets: Vec::new(),
            vst3_references: Vec::new(),
        };

        let (count, applied) =
            super::apply_tedsp_import_to_runtime(&core, &outcome, Some("sc-live")).unwrap();
        assert_eq!(count, 1);
        assert_eq!(applied.as_deref(), Some("sc-live"));
        let rack = core.playback().native().unwrap().dsp.rack_state();
        assert_eq!(rack.scene_id.as_deref(), Some("sc-live"));
        assert_eq!(rack.graph.nodes.len(), 1);
        assert_eq!(rack.graph.nodes[0].id, "lim-imported");
        assert!(rack.processing.eq_enabled);

        core.prepare_shutdown().unwrap();
    }

    #[test]
    fn peq_analyzer_poll_gating_and_refresh_clears_peak_hold_bins() {
        let mut m = DspWorkspaceModel::default();
        m.active_tab = twilight_ui::workspaces::AudioWorkspaceTab::Equalizer;
        m.eq_mode = twilight_ui::workspaces::EqMode::Graphic;
        m.overview.fft_enabled = true;
        assert!(!super::should_poll_vis_tap(&m));

        m.eq_mode = twilight_ui::workspaces::EqMode::Parametric;
        assert!(super::should_poll_vis_tap(&m));

        m.overview.fft_enabled = false;
        assert!(!super::should_poll_vis_tap(&m));

        m.overview.fft_enabled = true;
        super::apply_auto_eq_csv_text(
            &mut m,
            "HD650",
            "frequency,raw,target\n20,0,0\n1000,1,0\n",
        )
        .unwrap();
        // When in Headphone view with imported FR, analyzer polling pauses; switching back to Dsp resumes it.
        assert!(!super::should_poll_vis_tap(&m));
        m.eq_response_view = twilight_ui::workspaces::dsp_workspace::EqResponseView::Dsp;
        assert!(super::should_poll_vis_tap(&m));

        let mut domain = super::DomainState::default();
        domain.peak_hold_bins = vec![-12.0, -6.0, -3.0];
        domain.last_vis_poll = Some(std::time::Instant::now());
        m.overview.peak_hold_db = vec![-12.0, -6.0, -3.0];
        super::apply_overview_op(
            &mut domain,
            &mut m.overview,
            twilight_ui::workspaces::dsp_workspace::DspOverviewOp::Refresh,
        );
        assert!(domain.peak_hold_bins.is_empty());
        assert!(m.overview.peak_hold_db.is_empty());
        assert!(domain.last_vis_poll.is_none());
    }

    static GPUI_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    async fn wait_for_dsp(
        window: gpui::WindowHandle<super::TwilightDesktopApp>,
        cx: &mut gpui::AsyncApp,
        ready: impl Fn(&super::TwilightDesktopApp) -> bool,
        failure: &str,
    ) -> anyhow::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if window.update(cx, |app, window, cx| {
                app.tick_dsp_domain(window, cx);
                ready(app)
            })? {
                return Ok(());
            }
            anyhow::ensure!(std::time::Instant::now() < deadline, "{failure}");
            cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
        }
    }

    #[test]
    fn detached_dsp_window_lifecycle_and_bidirectional_sync() {
        let _gpui_guard = GPUI_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use gpui::AppContext as _;
        use std::sync::{Arc, Mutex};
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae};
        use twilight_ui::workspaces::{AudioWorkspaceTab, DspNodeKind};

        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().to_path_buf();
        unsafe {
            std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        }

        let result: Arc<Mutex<Option<anyhow::Result<()>>>> = Arc::new(Mutex::new(None));
        let finished = result.clone();

        gpui_platform::application().run(move |cx| {
            gpui_tokio::init(cx);
            crate::fonts::register_bundled_fonts(cx).expect("fonts");
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
            cx.set_global(super::dsp_editor_window::HiddenDetachedDspWindow);
            cx.set_quit_mode(gpui::QuitMode::Explicit);

            let setup = (|| -> anyhow::Result<_> {
                let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(
                    out.join("profile"),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.smtc_enabled = false;
                    s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
                    s.audio_device = "48000/2".into();
                })?;
                rt.app().attach_native_engine(Arc::new(tae::Engine::new()?))?;
                rt.app().playback().edit_output_parameter(
                    rt.app().settings(),
                    twilight_core::playback::OutputChange::BufferFrames(0),
                )?;

                let mut opts = crate::app_controller::main_window_options(cx);
                opts.show = false;
                opts.focus = false;
                let h = cx.open_window_sync(opts, |w, cx| {
                    cx.new(|cx| {
                        let mut v = crate::app_controller::TwilightDesktopApp::new(None, w, cx);
                        v.runtime = Some(rt.clone());
                        v.set_active_tool(Some(crate::app_controller::TitleBarTool::Dsp), cx);
                        v
                    })
                })?;
                Ok((rt, h))
            })();

            let (rt, h) = match setup {
                Ok(pair) => pair,
                Err(e) => {
                    *finished.lock().unwrap() = Some(Err(e));
                    cx.quit();
                    return;
                }
            };

            cx.spawn(async move |cx| {
                async fn pump(cx: &gpui::AsyncApp) {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                }
                let run = async {
                    pump(cx).await;

                    // 1. Open detached window via Event::OpenDetachedWindow -> single instance.
                    let main_any: gpui::AnyWindowHandle = h.into();
                    h.update(cx, |app, win, cx| {
                        let main_hwnd =
                            twilight_windows::auxiliary::dsp_editor::extract_hwnd_raw(win);
                        app.handle_dsp_domain_event(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd,
                                display_id: None,
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;

                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 2,
                        "expected main + detached window"
                    );
                    h.update(cx, |app, _, _| {
                        anyhow::ensure!(app.dsp_domain.detached_window.is_some());
                        anyhow::ensure!(app.dsp_domain.detached_alive.load(Ordering::Acquire));
                        anyhow::ensure!(app.shared.lock().unwrap().dsp_workspace.detached_window_open);
                        anyhow::ensure!(app.dsp_draft.is_some());
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // Draw detached window to verify full AudioWorkspaceView render + theme styling.
                    let det_handle = h.update(cx, |app, _, _| app.dsp_domain.detached_window.unwrap())?;
                    cx.update_window(det_handle.into(), |_, w, cx| {
                        w.refresh();
                        let _ = w.draw(cx);
                    })?;

                    // 2. Second OpenDetachedWindow + FocusDetachedWindow must NOT open a 3rd window.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd: None,
                                display_id: None,
                            },
                            cx,
                        );
                        app.handle_dsp_domain_event(super::Event::FocusDetachedWindow, cx);
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 2,
                        "duplicate detached window opened"
                    );

                    // 3. Create an unsaved draft + audition setting, then DockDetachedWindow -> preserves draft.
                    h.update(cx, |app, _, cx| {
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspSelectTab(AudioWorkspaceTab::DspRack),
                            cx,
                        );
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspAddNode(DspNodeKind::Crossfeed),
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::AuditionOp(
                                twilight_ui::workspaces::dsp_workspace::DspAuditionOp::SetDurationSeconds(24.0),
                            ),
                            cx,
                        );
                    })?;
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(g.dsp_workspace.dirty);
                        anyhow::ensure!(g.dsp_workspace.can_undo);
                        anyhow::ensure!((g.dsp_workspace.audition.duration_seconds - 24.0).abs() < 1e-6);
                        Ok::<_, anyhow::Error>(())
                    })??;

                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(super::Event::DockDetachedWindow, cx);
                    })?;
                    pump(cx).await;

                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 1,
                        "dock did not close detached window"
                    );
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(!g.dsp_workspace.detached_window_open);
                        anyhow::ensure!(app.dsp_domain.detached_window.is_none());
                        anyhow::ensure!(g.dsp_workspace.dirty, "dock lost unsaved dirty state");
                        anyhow::ensure!(g.dsp_workspace.can_undo, "dock lost undo stack");
                        anyhow::ensure!((g.dsp_workspace.audition.duration_seconds - 24.0).abs() < 1e-6);
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // 4. Re-open and close via OS WM_CLOSE -> on_window_should_close -> DetachedWindowClosed.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd: None,
                                display_id: None,
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    let det_hwnd = h.update(cx, |app, _, _| app.dsp_domain.detached_hwnd)?;
                    if let Some(raw) = det_hwnd {
                        anyhow::ensure!(
                            twilight_windows::auxiliary::dsp_editor::post_close_hwnd_raw(raw),
                            "WM_CLOSE post failed"
                        );
                    }
                    // Give 50ms ticker + WM_CLOSE time to drain Event::DetachedWindowClosed.
                    for _ in 0..5 {
                        pump(cx).await;
                    }
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 1,
                        "WM_CLOSE did not close detached window"
                    );
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(!g.dsp_workspace.detached_window_open);
                        anyhow::ensure!(app.dsp_domain.detached_window.is_none());
                        anyhow::ensure!(g.dsp_workspace.dirty, "WM_CLOSE lost unsaved dirty state");
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // 5. Bidirectional sync: re-open, apply EQ edit from detached queue, switch main tool away,
                    //    verify vis_tap polling & external engine revision sync, then verify main-drop teardown.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd: None,
                                display_id: None,
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    let det_handle =
                        h.update(cx, |app, _, _| app.dsp_domain.detached_window.unwrap())?;

                    // Save dirty draft via synthetic Ctrl+Z / Ctrl+Y / Ctrl+S KeyDownEvents on DetachedDspWindow.
                    det_handle.update(cx, |det, w, cx| {
                        det.focus_root(w, cx);
                    })?;
                    cx.update_window(det_handle.into(), |_, w, cx| {
                        w.refresh();
                        let _ = w.draw(cx);
                        w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-z").unwrap(), cx);
                    })?;
                    pump(cx).await;
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(!g.dsp_workspace.can_undo, "Ctrl+Z did not undo in DetachedDspWindow");
                        anyhow::ensure!(g.dsp_workspace.can_redo, "Ctrl+Z did not populate redo stack");
                        Ok::<_, anyhow::Error>(())
                    })??;
                    cx.update_window(det_handle.into(), |_, w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-y").unwrap(), cx);
                    })?;
                    pump(cx).await;
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(g.dsp_workspace.dirty, "Ctrl+Y did not redo dirty draft");
                        anyhow::ensure!(g.dsp_workspace.can_undo, "Ctrl+Y did not restore undo stack");
                        Ok::<_, anyhow::Error>(())
                    })??;
                    cx.update_window(det_handle.into(), |_, w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-s").unwrap(), cx);
                    })?;
                    pump(cx).await;
                    h.update(cx, |app, _, _| {
                        anyhow::ensure!(!app.shared.lock().unwrap().dsp_workspace.dirty, "Ctrl+S did not commit draft");
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // Switch main window away from DSP tool while detached window is open on Overview.
                    h.update(cx, |app, _, cx| {
                        app.set_active_tool(None, cx);
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspSelectTab(AudioWorkspaceTab::Overview),
                            cx,
                        );
                        app.dsp_domain.last_vis_poll = None;
                        app.dsp_domain.last_status_poll = None;
                    })?;
                    wait_for_dsp(h, cx, |app| app.dsp_domain.lease_active,
                        "visualization lease must stay active while detached Overview is open"
                    ).await?;

                    // External engine write (simulating HiFi Drawer / Settings) when draft is clean -> auto-syncs!
                    let native = rt.app().playback().native().unwrap();
                    let (base, prev_ack) = native.dsp.confirmed_rack()?;
                    let mut ext = base.clone();
                    ext.processing.crossfeed_enabled = !ext.processing.crossfeed_enabled;
                    ext.processing.crossfeed_strength = 0.61;
                    rt.app().save_dsp_rack(&base, ext)?;
                    h.update(cx, |app, _, _| {
                        app.dsp_domain.last_vis_poll = None;
                        app.dsp_domain.last_status_poll = None;
                    })?;
                    wait_for_dsp(h, cx, |app| {
                        let revision = app.shared.lock().unwrap().dsp_workspace.ack_revision;
                        revision.is_some_and(|r| r > prev_ack.revision)
                            && app.dsp_draft.as_ref().is_some_and(|d| {
                                (d.next.processing.crossfeed_strength - 0.61).abs() < 1e-6
                            })
                    }, "clean draft did not adopt external engine rack state").await?;

                    // Challenger Defect 2 regression: when overview.paused == true, spectrum polling freezes,
                    // yet 150ms dsp_graph_status() telemetry and clean-draft external sync MUST still run.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OverviewOp(
                                twilight_ui::workspaces::dsp_workspace::DspOverviewOp::TogglePause(true),
                            ),
                            cx,
                        );
                        anyhow::ensure!(app.shared.lock().unwrap().dsp_workspace.overview.paused);
                        Ok::<_, anyhow::Error>(())
                    })??;
                    let (base_paused, prev_paused_ack) = native.dsp.confirmed_rack()?;
                    let mut ext_paused = base_paused.clone();
                    ext_paused.processing.crossfeed_strength = 0.73;
                    rt.app().save_dsp_rack(&base_paused, ext_paused)?;
                    h.update(cx, |app, _, _| {
                        app.dsp_domain.last_vis_poll = None;
                        app.dsp_domain.last_status_poll = None;
                    })?;
                    wait_for_dsp(h, cx, |app| {
                        let revision = app.shared.lock().unwrap().dsp_workspace.ack_revision;
                        revision.is_some_and(|r| r > prev_paused_ack.revision)
                            && app.dsp_draft.as_ref().is_some_and(|d| {
                                (d.next.processing.crossfeed_strength - 0.73).abs() < 1e-6
                            })
                    }, "paused overview froze external rack synchronization").await?;
                    h.update(cx, |app, _, _| {
                        anyhow::ensure!(
                            app.dsp_domain.last_vis_poll.is_none(),
                            "spectrum capture must remain paused when overview.paused == true"
                        );
                        Ok::<_, anyhow::Error>(())
                    })??;
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OverviewOp(
                                twilight_ui::workspaces::dsp_workspace::DspOverviewOp::TogglePause(false),
                            ),
                            cx,
                        );
                    })?;

                    // Dirty draft must NOT be overwritten by another external engine write.
                    h.update(cx, |app, _, cx| {
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspSelectTab(AudioWorkspaceTab::DspRack),
                            cx,
                        );
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspAddNode(DspNodeKind::Meter),
                            cx,
                        );
                        anyhow::ensure!(app.shared.lock().unwrap().dsp_workspace.dirty);
                        Ok::<_, anyhow::Error>(())
                    })??;
                    let (base2, ack2) = native.dsp.confirmed_rack()?;
                    let mut ext2 = base2.clone();
                    ext2.processing.crossfeed_strength = 0.22;
                    rt.app().save_dsp_rack(&base2, ext2)?;
                    h.update(cx, |app, _, _| {
                        app.dsp_domain.last_status_poll = None;
                    })?;
                    wait_for_dsp(h, cx, |app| {
                        app.shared.lock().unwrap().dsp_workspace.ack_revision
                            .is_some_and(|r| r > ack2.revision)
                    }, "telemetry ack_revision did not update while dirty").await?;
                    h.update(cx, |app, _, _| {
                        anyhow::ensure!(
                            app.dsp_draft.as_ref().is_some_and(|d| d.dirty()),
                            "dirty draft was clobbered by external engine sync"
                        );
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // 6. Main window close/drop must automatically tear down DetachedDspWindow (zero leaks).
                    for task in h.update(cx, |app, _, _| app.suspend_audio_presentation())? {
                        task.await?;
                    }
                    rt.app().prepare_shutdown()?;
                    h.update(cx, |_, win, _| win.remove_window())?;
                    for _ in 0..4 {
                        pump(cx).await;
                    }
                    let rem_windows = cx.update(|cx| cx.windows().len());
                    anyhow::ensure!(
                        rem_windows == 0,
                        "detached window leaked after main window unload: {rem_windows} windows left",
                    );

                    Ok::<_, anyhow::Error>(())
                }
                .await;

                *finished.lock().unwrap() = Some(run);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

        match result.lock().unwrap().take() {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("detached_dsp_window_lifecycle_and_bidirectional_sync failed: {e:#}"),
            None => panic!("GPUI application exited without completing test"),
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn detached_dsp_dock_and_close_restore_minimized_and_hidden_main_window() {
        let _gpui_guard = GPUI_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use gpui::AppContext as _;
        use std::ffi::c_void;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae};
        use twilight_ui::workspaces::AudioWorkspaceTab;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsIconic, IsWindowVisible, SW_HIDE, SW_MINIMIZE, ShowWindow,
        };

        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().to_path_buf();
        unsafe {
            std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        }

        let result: Arc<Mutex<Option<anyhow::Result<()>>>> = Arc::new(Mutex::new(None));
        let finished = result.clone();

        // Intentionally do NOT set HiddenDetachedDspWindow so dock_detached_window and
        // on_detached_window_closed execute real cx.defer(main.update -> restore_and_activate_window).
        gpui_platform::application().run(move |cx| {
            gpui_tokio::init(cx);
            crate::fonts::register_bundled_fonts(cx).expect("fonts");
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
            cx.set_quit_mode(gpui::QuitMode::Explicit);

            let setup = (|| -> anyhow::Result<_> {
                let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(
                    out.join("profile"),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.smtc_enabled = false;
                    s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
                    s.audio_device = "48000/2".into();
                })?;
                rt.app().attach_native_engine(Arc::new(tae::Engine::new()?))?;
                rt.app().playback().edit_output_parameter(
                    rt.app().settings(),
                    twilight_core::playback::OutputChange::BufferFrames(0),
                )?;

                let mut opts = crate::app_controller::main_window_options(cx);
                opts.show = false;
                opts.focus = false;
                let h = cx.open_window_sync(opts, |w, cx| {
                    cx.new(|cx| {
                        let mut v = crate::app_controller::TwilightDesktopApp::new(None, w, cx);
                        v.runtime = Some(rt.clone());
                        v.set_active_tool(Some(crate::app_controller::TitleBarTool::Dsp), cx);
                        v
                    })
                })?;
                Ok((rt, h))
            })();

            let (rt, h) = match setup {
                Ok(pair) => pair,
                Err(e) => {
                    *finished.lock().unwrap() = Some(Err(e));
                    cx.quit();
                    return;
                }
            };

            cx.spawn(async move |cx| {
                async fn pump(cx: &gpui::AsyncApp) {
                    cx.background_executor()
                        .timer(Duration::from_millis(75))
                        .await;
                }
                let run = async {
                    pump(cx).await;

                    let main_any: gpui::AnyWindowHandle = h.into();
                    let main_hwnd_raw = h
                        .update(cx, |_, win, _| {
                            twilight_windows::auxiliary::dsp_editor::extract_hwnd_raw(win)
                        })?
                        .ok_or_else(|| anyhow::anyhow!("missing main HWND"))?;
                    let main_hwnd = HWND(main_hwnd_raw as *mut c_void);
                    let eq = h.update(cx, |app, _, _| app.event_queue.clone())?;

                    // 1. Open detached window via event_queue -> spawn_background_ticker update_in.
                    crate::app_controller::push_event(
                        &eq,
                        crate::app_controller::AppEvent::DspDomainEvent(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd: Some(main_hwnd_raw),
                                display_id: None,
                            },
                        ),
                    );
                    for _ in 0..6 {
                        pump(cx).await;
                        if cx.update(|cx| cx.windows().len()) == 2 {
                            break;
                        }
                    }
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 2,
                        "detached window did not open via event_queue"
                    );

                    // 2. Reviewer Finding 1: while main stays on TitleBarTool::Dsp (showing placeholder),
                    //    minimizing DetachedDspWindow must release vis_lease.
                    let det_hwnd_raw = h
                        .update(cx, |app, _, cx| {
                            app.dispatch_dsp_event(
                                crate::app_controller::AppEvent::DspSelectTab(
                                    AudioWorkspaceTab::Overview,
                                ),
                                cx,
                            );
                            app.dsp_domain.last_vis_poll = None;
                            app.dsp_domain.detached_hwnd
                        })?
                        .ok_or_else(|| anyhow::anyhow!("missing detached HWND"))?;
                    wait_for_dsp(h, cx, |app| app.dsp_domain.lease_active,
                        "detached window did not acquire its visualization lease"
                    ).await?;
                    let det_hwnd = HWND(det_hwnd_raw as *mut c_void);
                    unsafe {
                        let _ = ShowWindow(det_hwnd, SW_MINIMIZE);
                        anyhow::ensure!(IsIconic(det_hwnd).as_bool(), "detached HWND did not minimize");
                    }
                    wait_for_dsp(h, cx, |app| !app.dsp_domain.lease_active,
                        "visualization lease stayed active while detached window was minimized"
                    ).await?;

                    // 3. Challenger Defect 1a: minimize main window (SW_MINIMIZE), then dispatch
                    //    Event::DockDetachedWindow via event_queue -> weak_app.update_in.
                    //    cx.defer must run after update_in returns main Window to cx.windows,
                    //    clearing IsIconic(main_hwnd) and keeping main visible.
                    unsafe {
                        let _ = ShowWindow(main_hwnd, SW_MINIMIZE);
                        anyhow::ensure!(IsIconic(main_hwnd).as_bool(), "main HWND did not minimize");
                    }
                    crate::app_controller::push_event(
                        &eq,
                        crate::app_controller::AppEvent::DspDomainEvent(
                            super::Event::DockDetachedWindow,
                        ),
                    );
                    for _ in 0..6 {
                        pump(cx).await;
                        if cx.update(|cx| cx.windows().len()) == 1
                            && unsafe { !IsIconic(main_hwnd).as_bool() }
                        {
                            break;
                        }
                    }
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 1,
                        "DockDetachedWindow did not close detached window"
                    );
                    unsafe {
                        anyhow::ensure!(
                            !IsIconic(main_hwnd).as_bool(),
                            "DockDetachedWindow left main HWND minimized (IsIconic == true)"
                        );
                        anyhow::ensure!(
                            IsWindowVisible(main_hwnd).as_bool(),
                            "DockDetachedWindow left main HWND invisible"
                        );
                    }

                    // 4. Challenger Defect 1b: hide main window (SW_HIDE, Tray/MiniPlayer behavior),
                    //    re-open detached window, and close via WM_CLOSE -> Event::DetachedWindowClosed
                    //    drained through event_queue -> weak_app.update_in -> cx.defer.
                    crate::app_controller::push_event(
                        &eq,
                        crate::app_controller::AppEvent::DspDomainEvent(
                            super::Event::OpenDetachedWindow {
                                main_window: Some(main_any),
                                main_hwnd: Some(main_hwnd_raw),
                                display_id: None,
                            },
                        ),
                    );
                    for _ in 0..6 {
                        pump(cx).await;
                        if cx.update(|cx| cx.windows().len()) == 2 {
                            break;
                        }
                    }
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    let det_hwnd_raw_2 = h
                        .update(cx, |app, _, _| app.dsp_domain.detached_hwnd)?
                        .ok_or_else(|| anyhow::anyhow!("missing second detached HWND"))?;
                    unsafe {
                        let _ = ShowWindow(main_hwnd, SW_HIDE);
                        anyhow::ensure!(
                            !IsWindowVisible(main_hwnd).as_bool(),
                            "main HWND did not hide via SW_HIDE"
                        );
                    }
                    anyhow::ensure!(
                        twilight_windows::auxiliary::dsp_editor::post_close_hwnd_raw(det_hwnd_raw_2),
                        "WM_CLOSE post failed"
                    );
                    for _ in 0..8 {
                        pump(cx).await;
                        if cx.update(|cx| cx.windows().len()) == 1
                            && unsafe { IsWindowVisible(main_hwnd).as_bool() }
                        {
                            break;
                        }
                    }
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 1,
                        "WM_CLOSE did not close detached window"
                    );
                    unsafe {
                        anyhow::ensure!(
                            !IsIconic(main_hwnd).as_bool(),
                            "DetachedWindowClosed left main HWND minimized"
                        );
                        anyhow::ensure!(
                            IsWindowVisible(main_hwnd).as_bool(),
                            "DetachedWindowClosed left hidden main HWND invisible (SW_HIDE not restored)"
                        );
                    }

                    for task in h.update(cx, |app, _, _| app.suspend_audio_presentation())? {
                        task.await?;
                    }
                    rt.app().prepare_shutdown()?;
                    h.update(cx, |_, win, _| win.remove_window())?;
                    for _ in 0..4 {
                        pump(cx).await;
                    }
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 0);
                    Ok::<_, anyhow::Error>(())
                }
                .await;

                *finished.lock().unwrap() = Some(run);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

        match result.lock().unwrap().take() {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("detached_dsp_dock_and_close_restore_minimized_and_hidden_main_window failed: {e:#}"),
            None => panic!("GPUI application exited without completing test"),
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn vst3_editor_controller_lifecycle_gating_cleanup_and_bidirectional_sync() {
        let _gpui_guard = GPUI_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use gpui::AppContext as _;
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae};
        use twilight_ui::workspaces::DspNodeKind;

        const FIXTURE_CLASS_ID: &str = "A1B2C3D4E5F647899ABCDEF012345678";

        let build_dir = std::env::var_os("TAE_VST3_MSVC_BUILD_DIR")
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from(r"D:\TwilightEchoDependencies\builds\vst3-msvc"));
        let bin_dir = build_dir.join("bin").join("Release");
        let fixture = build_dir.join("tests").join("Vst3EditorFixture.vst3");
        if !bin_dir.join("twilight-vst3-host.exe").is_file()
            || !bin_dir.join("twilight-vst3-scanner.exe").is_file()
            || !fixture.exists()
        {
            panic!(
                "VST3 MSVC binaries/fixture missing under {}",
                build_dir.display()
            );
        }

        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().to_path_buf();
        unsafe {
            std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        }

        let result: Arc<Mutex<Option<anyhow::Result<()>>>> = Arc::new(Mutex::new(None));
        let finished = result.clone();

        gpui_platform::application().run(move |cx| {
            gpui_tokio::init(cx);
            crate::fonts::register_bundled_fonts(cx).expect("fonts");
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
            cx.set_global(super::dsp_editor_window::HiddenDetachedDspWindow);
            cx.set_quit_mode(gpui::QuitMode::Explicit);

            let setup = (|| -> anyhow::Result<_> {
                let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(
                    out.join("profile"),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.smtc_enabled = false;
                    s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
                    s.audio_device = "48000/2".into();
                })?;
                rt.app().attach_native_engine(Arc::new(tae::Engine::new()?))?;
                rt.app().playback().edit_output_parameter(
                    rt.app().settings(),
                    twilight_core::playback::OutputChange::BufferFrames(0),
                )?;
                let stack = rt.app().playback().native().unwrap();
                stack.vst3.set_helper_search_dirs(vec![bin_dir.clone()]);
                stack
                    .vst3
                    .set_allowed_roots(vec![fixture.parent().unwrap().to_path_buf()]);
                let scanned = stack.vst3.scan_module(&fixture)?;
                anyhow::ensure!(scanned.len() == 1 && scanned[0].has_editor);
                // Register a second mock entry to test AssignVst3 plugin-change cleanup.
                let mut alt_entry = scanned[0].clone();
                alt_entry.class_id = "ALT-NO-EDITOR-1".into();
                alt_entry.name = "AltPlugin".into();
                alt_entry.has_editor = false;
                stack.vst3.register_entry(alt_entry);

                let mut opts = crate::app_controller::main_window_options(cx);
                opts.show = false;
                opts.focus = false;
                let h = cx.open_window_sync(opts, |w, cx| {
                    cx.new(|cx| {
                        let mut v = crate::app_controller::TwilightDesktopApp::new(None, w, cx);
                        v.runtime = Some(rt.clone());
                        v.set_active_tool(Some(crate::app_controller::TitleBarTool::Dsp), cx);
                        v
                    })
                })?;
                Ok((rt, h))
            })();

            let (rt, h) = match setup {
                Ok(pair) => pair,
                Err(e) => {
                    *finished.lock().unwrap() = Some(Err(e));
                    cx.quit();
                    return;
                }
            };

            cx.spawn(async move |cx| {
                async fn pump(cx: &gpui::AsyncApp) {
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                }
                let run = async {
                    pump(cx).await;

                    // Verify DetachedDspWindow and main share build_dsp_actions with VST3 editor callbacks.
                    let eq = h.update(cx, |app, _, _| app.event_queue.clone())?;
                    let actions = super::build_dsp_actions(eq);
                    anyhow::ensure!(actions.on_open_vst3_editor.is_some());
                    anyhow::ensure!(actions.on_close_vst3_editor.is_some());

                    // Add a Vst3Plugin node and assign Vst3EditorFixture.
                    let node_id = h.update(cx, |app, _, cx| {
                        app.refresh_dsp_library_projection();
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspAddNode(DspNodeKind::Vst3Plugin),
                            cx,
                        );
                        let g = app.shared.lock().unwrap();
                        anyhow::ensure!(
                            g.dsp_workspace
                                .vst3_catalog
                                .iter()
                                .any(|s| s.catalog_id == FIXTURE_CLASS_ID && s.has_editor),
                            "catalog projection missing has_editor"
                        );
                        let nid = g
                            .dsp_workspace
                            .nodes
                            .iter()
                            .find(|n| n.kind == DspNodeKind::Vst3Plugin)
                            .map(|n| n.id.clone())
                            .ok_or_else(|| anyhow::anyhow!("missing Vst3Plugin node"))?;
                        drop(g);
                        app.handle_dsp_domain_event(
                            super::Event::AssignVst3(nid.clone(), FIXTURE_CLASS_ID.into()),
                            cx,
                        );
                        let g = app.shared.lock().unwrap();
                        let view = g
                            .dsp_workspace
                            .nodes
                            .iter()
                            .find(|n| n.id == nid)
                            .unwrap();
                        anyhow::ensure!(view.vst3_has_editor, "DspNodeView missing vst3_has_editor");
                        anyhow::ensure!(!view.vst3_editor_open);
                        Ok::<_, anyhow::Error>(nid)
                    })??;

                    // 1. Open editor -> single DspEditorWindow + valid child HWND + duplicate guard.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    h.update(cx, |app, _, _| {
                        let slot = app.dsp_domain.vst3_editors.get(&node_id).unwrap();
                        anyhow::ensure!(slot.session.is_alive());
                        anyhow::ensure!(slot.session.child_hwnd_raw() != 0);
                        let g = app.shared.lock().unwrap();
                        let view = g.dsp_workspace.nodes.iter().find(|n| n.id == node_id).unwrap();
                        anyhow::ensure!(view.vst3_editor_open);
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // 2. Bidirectional param sync + echo suppression + IPlugFrame::resizeView.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::SetVst3Param(node_id.clone(), 1, 0.42),
                            cx,
                        );
                        // Trigger fixture EditTrigger (param 3) -> performEdit(1, 0.77) + endEdit(1).
                        app.handle_dsp_domain_event(
                            super::Event::SetVst3Param(node_id.clone(), 3, 1.0),
                            cx,
                        );
                        // Trigger fixture ResizeTrigger (param 2) -> resizeView(540, 360).
                        app.handle_dsp_domain_event(
                            super::Event::SetVst3Param(node_id.clone(), 2, 1.0),
                            cx,
                        );
                    })?;
                    for _ in 0..8 {
                        pump(cx).await;
                        let synced = h.update(cx, |app, window, cx| {
                            app.tick_dsp_domain(window, cx);
                            let g = app.shared.lock().unwrap();
                            let v = g
                                .dsp_workspace
                                .nodes
                                .iter()
                                .find(|n| n.id == node_id)
                                .and_then(|n| n.vst3_params.iter().find(|p| p.id == 1))
                                .map(|p| p.normalized_value)
                                .unwrap_or(0.0);
                            (v - 0.77).abs() < 1e-6 && !g.dsp_workspace.dirty
                        })?;
                        if synced {
                            break;
                        }
                    }
                    h.update(cx, |app, _, _| {
                        let g = app.shared.lock().unwrap();
                        let v = g
                            .dsp_workspace
                            .nodes
                            .iter()
                            .find(|n| n.id == node_id)
                            .and_then(|n| n.vst3_params.iter().find(|p| p.id == 1))
                            .map(|p| p.normalized_value)
                            .unwrap_or(0.0);
                        anyhow::ensure!((v - 0.77).abs() < 1e-6, "expected 0.77, got {v}");
                        anyhow::ensure!(!g.dsp_workspace.dirty, "endEdit flush should save rack");
                        Ok::<_, anyhow::Error>(())
                    })??;

                    // 3. Cleanup on CloseVst3Editor.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::CloseVst3Editor(node_id.clone()),
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 1);

                    // 4. Cleanup on SetPluginEnabled(false) and ToggleEnabled(false).
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::Vst3Op(
                                twilight_ui::workspaces::dsp_workspace::DspVst3Op::SetPluginEnabled(
                                    FIXTURE_CLASS_ID.into(),
                                    false,
                                ),
                            ),
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 1);

                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::Vst3Op(
                                twilight_ui::workspaces::dsp_workspace::DspVst3Op::SetPluginEnabled(
                                    FIXTURE_CLASS_ID.into(),
                                    true,
                                ),
                            ),
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::Vst3Op(
                                twilight_ui::workspaces::dsp_workspace::DspVst3Op::ToggleEnabled(
                                    false,
                                ),
                            ),
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 1);

                    // 5. Cleanup on AssignVst3 change & DspRemoveNode.
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::Vst3Op(
                                twilight_ui::workspaces::dsp_workspace::DspVst3Op::ToggleEnabled(
                                    true,
                                ),
                            ),
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::AssignVst3(node_id.clone(), "ALT-NO-EDITOR-1".into()),
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 1);

                    h.update(cx, |app, _, cx| {
                        app.handle_dsp_domain_event(
                            super::Event::AssignVst3(node_id.clone(), FIXTURE_CLASS_ID.into()),
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: node_id.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    h.update(cx, |app, _, cx| {
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspRemoveNode(node_id.clone()),
                            cx,
                        );
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 1);

                    // 6. Re-add + open, then Afterglow / main window unload -> zero leaked windows.
                    let node_id_2 = h.update(cx, |app, _, cx| {
                        app.dispatch_dsp_event(
                            crate::app_controller::AppEvent::DspAddNode(DspNodeKind::Vst3Plugin),
                            cx,
                        );
                        let nid = app
                            .shared
                            .lock()
                            .unwrap()
                            .dsp_workspace
                            .nodes
                            .iter()
                            .find(|n| n.kind == DspNodeKind::Vst3Plugin)
                            .unwrap()
                            .id
                            .clone();
                        app.handle_dsp_domain_event(
                            super::Event::AssignVst3(nid.clone(), FIXTURE_CLASS_ID.into()),
                            cx,
                        );
                        app.handle_dsp_domain_event(
                            super::Event::OpenVst3Editor {
                                node_id: nid.clone(),
                                display_id: None,
                                scale_factor: Some(1.0),
                            },
                            cx,
                        );
                        nid
                    })?;
                    pump(cx).await;
                    anyhow::ensure!(cx.update(|cx| cx.windows().len()) == 2);
                    let _ = node_id_2;

                    for task in h.update(cx, |app, _, _| app.suspend_audio_presentation())? {
                        task.await?;
                    }
                    rt.app().prepare_shutdown()?;
                    h.update(cx, |_, win, _| win.remove_window())?;
                    for _ in 0..4 {
                        pump(cx).await;
                    }
                    anyhow::ensure!(
                        cx.update(|cx| cx.windows().len()) == 0,
                        "VST3 editor window leaked after main window unload"
                    );
                    Ok::<_, anyhow::Error>(())
                }
                .await;

                *finished.lock().unwrap() = Some(run);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

        match result.lock().unwrap().take() {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("vst3_editor_controller_lifecycle_gating_cleanup_and_bidirectional_sync failed: {e:#}"),
            None => panic!("GPUI application exited without completing test"),
        }
    }
}
