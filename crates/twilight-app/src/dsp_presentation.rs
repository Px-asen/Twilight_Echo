use super::super::audio_presentation::PollWorker;
use gpui::App;
use std::sync::Arc;
use twilight_core::{
    TwilightRuntime,
    tae::{
        VisualizationLease,
        dsp::RackState,
        types::{DspGraphStatus, VisualizationData, VisualizationOptions},
    },
};
use twilight_ui::workspaces::AudioWorkspaceTab;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SpectrumDemand {
    pub tab: AudioWorkspaceTab,
    pub detached: bool,
    pub fft_size: usize,
    pub paused: bool,
    pub epoch: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DraftRevision {
    Unloaded,
    Clean(u64),
    Dirty,
}

pub(super) struct Request {
    pub engine_generation: u64,
    pub spectrum: Option<SpectrumDemand>,
    pub capture: bool,
    pub graph_status: bool,
    pub draft: DraftRevision,
}

pub(super) struct Sample {
    pub request: Request,
    pub lease_active: bool,
    pub spectrum: Option<VisualizationData>,
    pub graph: Option<DspGraphStatus>,
    pub rack: Option<(RackState, DspGraphStatus)>,
}

pub(super) type DspPoll = PollWorker<Request, Sample>;

pub(super) fn start(runtime: Arc<TwilightRuntime>, cx: &App) -> DspPoll {
    PollWorker::new(
        cx,
        None::<VisualizationLease>,
        move |lease, request: Request| {
            let playback = runtime.app().playback();
            if request.spectrum.is_none() {
                *lease = None;
            }
            let mut sample = Sample {
                request,
                lease_active: lease.is_some(),
                spectrum: None,
                graph: None,
                rack: None,
            };
            let Some(stack) = playback.native() else {
                *lease = None;
                sample.lease_active = false;
                return sample;
            };
            if playback.audio_recovery_state().busy()
                || stack.engine.generation() != sample.request.engine_generation
            {
                return sample;
            }
            if let Some(demand) = sample.request.spectrum {
                if lease.is_none() {
                    *lease = stack.vis_tap.acquire().ok();
                }
                sample.lease_active = lease.is_some();
                if sample.lease_active && sample.request.capture {
                    sample.spectrum = stack
                        .vis_tap
                        .capture(&VisualizationOptions {
                            spectrum_points: demand.fft_size.max(2048) as u32,
                            waveform_points: 0,
                            spectrogram_frames: 0,
                            oscilloscope_points: 0,
                            ..Default::default()
                        })
                        .ok();
                }
            }
            if sample.request.graph_status {
                sample.graph = stack.engine.dsp_graph_status().ok();
                let reload = match sample.request.draft {
                    DraftRevision::Unloaded => true,
                    DraftRevision::Clean(revision) => sample
                        .graph
                        .as_ref()
                        .is_some_and(|graph| graph.revision > revision),
                    DraftRevision::Dirty => false,
                };
                if reload {
                    sample.rack = stack.dsp.confirmed_rack().ok();
                }
            }
            sample
        },
    )
}
